use std::collections::HashSet;
use std::path::PathBuf;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Block, Expr, ExprAsync, ExprCall, ExprClosure, ExprForLoop, ExprLoop, ExprMacro,
    ExprWhile, ImplItemFn, ItemFn, ItemMod, Local, Macro, Stmt, TraitItemFn,
};

use crate::analyzer::AnalyzeOptions;
use crate::analyzer::callgraph::{CallGraph, FnKey, TransitiveHit};
use crate::analyzer::scope::{FileImports, FnScope};
use crate::analyzer::suppression::SuppressionMap;
use crate::model::{
    AuditContext, Confidence, Finding, RuleCategory, RuleEntry, Severity, SourceSpan,
};
use crate::parser::{
    is_futures_select_macro_path, is_select_macro_path, is_try_join_macro_path,
    parse_futures_select_macro, parse_select_macro, parse_try_join_macro,
};
use crate::rules::RuleRegistry;

const FUTURE_COMBINATORS: &[&str] = &[
    "fuse",
    "boxed",
    "boxed_local",
    "map",
    "map_ok",
    "map_err",
    "and_then",
    "or_else",
    "then",
    "inspect",
    "into_future",
    "as_mut",
];

pub struct CancelAuditVisitor<'a> {
    file: PathBuf,
    lines: Vec<&'a str>,
    registry: &'a RuleRegistry,
    options: &'a AnalyzeOptions,
    imports: FileImports,
    suppressions: SuppressionMap,
    call_graph: Option<&'a CallGraph>,
    scopes: Vec<FnScope>,
    loop_depth: usize,
    in_async_fn: bool,
    pub findings: Vec<Finding>,
    pub parse_warnings: Vec<String>,
}

impl<'a> CancelAuditVisitor<'a> {
    pub fn new(
        file: PathBuf,
        source: &'a str,
        registry: &'a RuleRegistry,
        options: &'a AnalyzeOptions,
        imports: FileImports,
        suppressions: SuppressionMap,
        call_graph: Option<&'a CallGraph>,
    ) -> Self {
        Self {
            file,
            lines: source.lines().collect(),
            registry,
            options,
            imports,
            suppressions,
            call_graph,
            scopes: vec![FnScope::new()],
            loop_depth: 0,
            in_async_fn: false,
            findings: Vec::new(),
            parse_warnings: Vec::new(),
        }
    }

    fn current_scope_mut(&mut self) -> &mut FnScope {
        if self.scopes.is_empty() {
            self.scopes.push(FnScope::new());
        }
        self.scopes.last_mut().expect("scope stack is non-empty")
    }

    fn resolve_ident(&self, ident: &str) -> Option<(syn::Expr, usize, bool)> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.resolve_ident(ident) {
                return Some((
                    binding.init_expr.clone(),
                    binding.loop_depth,
                    binding.is_pinned,
                ));
            }
        }
        None
    }

    fn is_safe_resumable_ref(&self, expr: &Expr) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|scope| scope.is_safe_resumable_ref(expr, self.loop_depth))
    }

    fn snippet_at(&self, line: usize) -> String {
        if line == 0 {
            return String::new();
        }
        self.lines
            .get(line - 1)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    fn compute_confidence(&self, rule: &RuleEntry, explicit_tokio_path: bool) -> Confidence {
        if rule.id == "CA010" {
            // Only flag `wait()` when `tokio::sync::Barrier` is imported so
            // cancel-safe `tokio::process::Child::wait()` never false-positives.
            if self.imports.imports_barrier && self.options.has_tokio_dep {
                Confidence::High
            } else if self.imports.imports_barrier {
                Confidence::Medium
            } else {
                Confidence::Low
            }
        } else if rule.id == "CA009" {
            if self.options.has_tokio_dep
                && (self.imports.imports_mpsc || self.imports.uses_tokio)
                && self.in_async_fn
            {
                Confidence::High
            } else if self.options.has_tokio_dep || self.imports.uses_tokio {
                Confidence::Medium
            } else {
                Confidence::Low
            }
        } else if (self.options.has_tokio_dep && self.imports.uses_tokio) || explicit_tokio_path {
            Confidence::High
        } else if self.options.has_tokio_dep || self.imports.uses_tokio {
            Confidence::Medium
        } else {
            Confidence::Low
        }
    }

    fn record_finding(
        &mut self,
        rule: &RuleEntry,
        span: proc_macro2::Span,
        context: AuditContext,
        explicit_tokio_path: bool,
        extra_suppression_lines: &[usize],
    ) {
        if self.options.disabled_rules.contains(&rule.id) {
            return;
        }

        let confidence = self.compute_confidence(rule, explicit_tokio_path);
        if confidence < self.options.min_confidence {
            return;
        }

        let severity = effective_severity(rule, context);
        if severity < self.options.min_severity {
            return;
        }

        let source_span = SourceSpan::from_proc_macro_span(self.file.clone(), span);
        if self.suppressions.is_suppressed(source_span.line, &rule.id)
            || extra_suppression_lines
                .iter()
                .any(|&ln| self.suppressions.is_suppressed(ln, &rule.id))
        {
            return;
        }

        let snippet = self.snippet_at(source_span.line);
        self.findings.push(Finding {
            rule_id: rule.id.clone(),
            symbol: rule.symbol.clone(),
            category: rule.category,
            severity,
            confidence,
            context,
            span: source_span,
            snippet,
            message: rule.message.clone(),
            suggested_fix: rule.suggested_fix.clone(),
            doc_url: rule.doc_url.clone(),
            call_chain: Vec::new(),
        });
    }

    fn record_transitive_hit(
        &mut self,
        hit: &TransitiveHit,
        span: proc_macro2::Span,
        context: AuditContext,
        extra_suppression_lines: &[usize],
    ) {
        if self.options.disabled_rules.contains(&hit.rule.id) {
            return;
        }

        let confidence = if hit.rule.id == "CA010" {
            if hit.imports_barrier && hit.has_tokio_dep {
                Confidence::High
            } else if hit.imports_barrier {
                Confidence::Medium
            } else {
                Confidence::Low
            }
        } else if (hit.has_tokio_dep && hit.uses_tokio) || hit.explicit_tokio_path {
            Confidence::High
        } else if hit.has_tokio_dep || hit.uses_tokio {
            Confidence::Medium
        } else {
            Confidence::Low
        };
        if confidence < self.options.min_confidence {
            return;
        }

        let severity = effective_severity(&hit.rule, context);
        if severity < self.options.min_severity {
            return;
        }

        let source_span = SourceSpan::from_proc_macro_span(self.file.clone(), span);
        if self
            .suppressions
            .is_suppressed(source_span.line, &hit.rule.id)
            || extra_suppression_lines
                .iter()
                .any(|&ln| self.suppressions.is_suppressed(ln, &hit.rule.id))
        {
            return;
        }

        let snippet = self.snippet_at(source_span.line);
        self.findings.push(Finding {
            rule_id: hit.rule.id.clone(),
            symbol: hit.rule.symbol.clone(),
            category: hit.rule.category,
            severity,
            confidence,
            context,
            span: source_span,
            snippet,
            message: format!(
                "Indirect cancel-unsafe call via `{}`: {}",
                hit.chain.join(" -> "),
                hit.rule.message
            ),
            suggested_fix: hit.rule.suggested_fix.clone(),
            doc_url: hit.rule.doc_url.clone(),
            call_chain: hit.chain.clone(),
        });
    }

    fn handle_macro(&mut self, mac: &Macro) -> bool {
        let loop_depth = self.loop_depth;
        if self.current_scope_mut().handle_pin_macro(mac, loop_depth) {
            return true;
        }

        let macro_line = mac.path.span().start().line;
        let explicit_tokio = mac
            .path
            .segments
            .first()
            .is_some_and(|s| s.ident == "tokio");

        if is_try_join_macro_path(&mac.path, self.imports.imports_try_join) {
            let parsed = match parse_try_join_macro(mac.tokens.clone()) {
                Ok(p) => p,
                Err(err) => {
                    self.parse_warnings.push(format!(
                        "{}:{}: failed to parse try_join! macro: {err}",
                        self.file.display(),
                        macro_line
                    ));
                    return true;
                }
            };
            for fut in &parsed.futures {
                let branch_line = fut.span().start().line;
                let mut visited = HashSet::new();
                self.inspect_raced_expr(
                    fut,
                    AuditContext::TryJoinBranch,
                    explicit_tokio,
                    &[macro_line, branch_line],
                    &mut visited,
                );
            }
            return true;
        }

        let is_bare_select = mac.path.is_ident("select");
        if is_futures_select_macro_path(&mac.path, self.imports.imports_futures_select)
            && (!is_bare_select || !self.imports.imports_select)
        {
            return self.handle_futures_select_macro(mac, macro_line, explicit_tokio);
        }

        if !is_select_macro_path(&mac.path, self.imports.imports_select) {
            return false;
        }

        let parsed = match parse_select_macro(mac.tokens.clone()) {
            Ok(p) => p,
            Err(err) => {
                // If bare `select!` uses futures syntax (`complete =>` / `default =>`), try that parser.
                if is_bare_select && parse_futures_select_macro(mac.tokens.clone()).is_ok() {
                    return self.handle_futures_select_macro(mac, macro_line, false);
                }
                self.parse_warnings.push(format!(
                    "{}:{}: failed to parse select! macro: {err}",
                    self.file.display(),
                    macro_line
                ));
                return true;
            }
        };

        let context = if self.loop_depth > 0 {
            AuditContext::LoopSelectBranch
        } else {
            AuditContext::SelectBranch
        };

        for branch in &parsed.branches {
            let branch_line = branch.future_expr.span().start().line;
            let mut visited = HashSet::new();
            self.inspect_raced_expr(
                &branch.future_expr,
                context,
                explicit_tokio,
                &[macro_line, branch_line],
                &mut visited,
            );
            if let Some(guard) = &branch.guard {
                visit::visit_expr(self, guard);
            }
            visit::visit_expr(self, &branch.handler);
        }

        if let Some(else_expr) = &parsed.else_branch {
            visit::visit_expr(self, else_expr);
        }

        true
    }

    fn handle_futures_select_macro(
        &mut self,
        mac: &Macro,
        macro_line: usize,
        explicit_tokio: bool,
    ) -> bool {
        let parsed = match parse_futures_select_macro(mac.tokens.clone()) {
            Ok(p) => p,
            Err(err) => {
                self.parse_warnings.push(format!(
                    "{}:{}: failed to parse futures::select! macro: {err}",
                    self.file.display(),
                    macro_line
                ));
                return true;
            }
        };

        let context = if self.loop_depth > 0 {
            AuditContext::LoopFuturesSelectBranch
        } else {
            AuditContext::FuturesSelectBranch
        };

        for branch in &parsed.branches {
            let branch_line = branch.future_expr.span().start().line;
            let mut visited = HashSet::new();
            self.inspect_raced_expr(
                &branch.future_expr,
                context,
                explicit_tokio,
                &[macro_line, branch_line],
                &mut visited,
            );
            visit::visit_expr(self, &branch.handler);
        }
        if let Some(complete) = &parsed.complete_branch {
            visit::visit_expr(self, complete);
        }
        if let Some(default_expr) = &parsed.default_branch {
            visit::visit_expr(self, default_expr);
        }
        true
    }

    fn inspect_raced_expr(
        &mut self,
        expr: &Expr,
        context: AuditContext,
        explicit_tokio_hint: bool,
        suppression_lines: &[usize],
        visited_idents: &mut HashSet<String>,
    ) {
        if self.is_safe_resumable_ref(expr) {
            return;
        }

        match expr {
            Expr::MethodCall(mc) => {
                let name = mc.method.to_string();
                let arity = mc.args.len();
                if let Some(rule) = self.registry.match_method(&name, arity).cloned() {
                    self.record_finding(
                        &rule,
                        mc.method.span(),
                        context,
                        explicit_tokio_hint,
                        suppression_lines,
                    );
                } else if let Some(cg) = self.call_graph
                    && self.options.max_depth > 0
                    && !FUTURE_COMBINATORS.contains(&name.as_str())
                {
                    let key = FnKey {
                        name: name.clone(),
                        arity,
                        is_method: true,
                    };
                    let hits = cg.resolve_call(&key, &self.file, self.options.max_depth);
                    for hit in hits {
                        self.record_transitive_hit(
                            &hit,
                            mc.method.span(),
                            context,
                            suppression_lines,
                        );
                    }
                }
                if FUTURE_COMBINATORS.contains(&name.as_str()) {
                    self.inspect_raced_expr(
                        &mc.receiver,
                        context,
                        explicit_tokio_hint,
                        suppression_lines,
                        visited_idents,
                    );
                }
            }
            Expr::Call(call) => {
                if let Expr::Path(ep) = &*call.func {
                    let segs: Vec<String> = ep
                        .path
                        .segments
                        .iter()
                        .map(|s| s.ident.to_string())
                        .collect();

                    // Unwrap Box::pin(inner) / Pin::new(inner)
                    if matches!(
                        segs.as_slice(),
                        [a, b] if (a == "Box" || a == "Pin") && (b == "pin" || b == "new")
                    ) && call.args.len() == 1
                    {
                        self.inspect_raced_expr(
                            &call.args[0],
                            context,
                            explicit_tokio_hint,
                            suppression_lines,
                            visited_idents,
                        );
                        return;
                    }

                    // Match tokio::io::{copy, copy_buf, copy_bidirectional}
                    let qualified_io = matches!(
                        segs.as_slice(),
                        [a, b, _] if a == "tokio" && b == "io"
                    ) || matches!(segs.as_slice(), [a, _] if a == "io");
                    let bare_imported = segs.len() == 1 && self.imports.imports_io_copy;
                    if (qualified_io || bare_imported)
                        && let Some(rule) =
                            self.registry.match_free_fn(&segs, call.args.len()).cloned()
                    {
                        let explicit_tokio = segs.first().is_some_and(|s| s == "tokio");
                        self.record_finding(
                            &rule,
                            ep.path.span(),
                            context,
                            explicit_tokio || explicit_tokio_hint,
                            suppression_lines,
                        );
                    } else if let Some(cg) = self.call_graph
                        && self.options.max_depth > 0
                        && let Some(last) = segs.last()
                    {
                        let key = FnKey {
                            name: last.clone(),
                            arity: call.args.len(),
                            is_method: false,
                        };
                        let hits = cg.resolve_call(&key, &self.file, self.options.max_depth);
                        for hit in hits {
                            self.record_transitive_hit(
                                &hit,
                                ep.path.span(),
                                context,
                                suppression_lines,
                            );
                        }
                    }
                }
            }
            Expr::Async(expr_async) => {
                self.inspect_async_block(
                    &expr_async.block,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Path(ep) => {
                if let Some(ident) = ep.path.get_ident() {
                    let name = ident.to_string();
                    if visited_idents.insert(name.clone()) {
                        if let Some((init_expr, _, _)) = self.resolve_ident(&name) {
                            let use_line = ident.span().start().line;
                            let mut lines = suppression_lines.to_vec();
                            lines.push(use_line);
                            self.inspect_raced_expr(
                                &init_expr,
                                context,
                                explicit_tokio_hint,
                                &lines,
                                visited_idents,
                            );
                        }
                        visited_idents.remove(&name);
                    }
                }
            }
            Expr::Reference(r) => {
                self.inspect_raced_expr(
                    &r.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Paren(p) => {
                self.inspect_raced_expr(
                    &p.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Group(g) => {
                self.inspect_raced_expr(
                    &g.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Try(t) => {
                self.inspect_raced_expr(
                    &t.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Await(a) => {
                self.inspect_raced_expr(
                    &a.base,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Block(b) => {
                self.inspect_async_block(
                    &b.block,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            _ => {}
        }
    }

    fn inspect_async_block(
        &mut self,
        block: &Block,
        context: AuditContext,
        explicit_tokio_hint: bool,
        suppression_lines: &[usize],
        visited_idents: &mut HashSet<String>,
    ) {
        let prev_async = self.in_async_fn;
        self.in_async_fn = true;
        self.scopes.push(FnScope::new());

        for stmt in &block.stmts {
            match stmt {
                Stmt::Local(local) => {
                    let loop_depth = self.loop_depth;
                    self.current_scope_mut().record_local(local, loop_depth);
                    if let Some(init) = &local.init {
                        self.inspect_awaits_in_expr(
                            &init.expr,
                            context,
                            explicit_tokio_hint,
                            suppression_lines,
                            visited_idents,
                        );
                    }
                }
                Stmt::Expr(expr, _) => {
                    self.inspect_awaits_in_expr(
                        expr,
                        context,
                        explicit_tokio_hint,
                        suppression_lines,
                        visited_idents,
                    );
                }
                Stmt::Macro(stmt_mac) => {
                    self.handle_macro(&stmt_mac.mac);
                }
                Stmt::Item(_) => {}
            }
        }

        self.scopes.pop();
        self.in_async_fn = prev_async;
    }

    fn inspect_awaits_in_expr(
        &mut self,
        expr: &Expr,
        context: AuditContext,
        explicit_tokio_hint: bool,
        suppression_lines: &[usize],
        visited_idents: &mut HashSet<String>,
    ) {
        match expr {
            Expr::Await(a) => {
                self.inspect_raced_expr(
                    &a.base,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Macro(em) => {
                self.handle_macro(&em.mac);
            }
            Expr::Try(t) => {
                self.inspect_awaits_in_expr(
                    &t.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Block(b) => {
                self.inspect_async_block(
                    &b.block,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::If(e_if) => {
                self.inspect_awaits_in_expr(
                    &e_if.cond,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
                self.inspect_async_block(
                    &e_if.then_branch,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
                if let Some((_, else_branch)) = &e_if.else_branch {
                    self.inspect_awaits_in_expr(
                        else_branch,
                        context,
                        explicit_tokio_hint,
                        suppression_lines,
                        visited_idents,
                    );
                }
            }
            Expr::Match(e_match) => {
                for arm in &e_match.arms {
                    self.inspect_awaits_in_expr(
                        &arm.body,
                        context,
                        explicit_tokio_hint,
                        suppression_lines,
                        visited_idents,
                    );
                }
            }
            Expr::Paren(p) => {
                self.inspect_awaits_in_expr(
                    &p.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Group(g) => {
                self.inspect_awaits_in_expr(
                    &g.expr,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
            }
            Expr::Loop(l) => {
                self.loop_depth += 1;
                self.inspect_async_block(
                    &l.body,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
                self.loop_depth -= 1;
            }
            Expr::While(w) => {
                self.loop_depth += 1;
                self.inspect_async_block(
                    &w.body,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
                self.loop_depth -= 1;
            }
            Expr::ForLoop(f) => {
                self.loop_depth += 1;
                self.inspect_async_block(
                    &f.body,
                    context,
                    explicit_tokio_hint,
                    suppression_lines,
                    visited_idents,
                );
                self.loop_depth -= 1;
            }
            // If an async block returns a future directly without .await (e.g. tail expr inside `Block`)
            Expr::MethodCall(_) | Expr::Call(_) | Expr::Path(_) => {}
            _ => {}
        }
    }

    fn is_timeout_call(&self, call: &ExprCall) -> Option<bool> {
        if call.args.len() != 2 {
            return None;
        }
        let Expr::Path(ep) = &*call.func else {
            return None;
        };
        let segs: Vec<String> = ep
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let last = segs.last()?.as_str();
        if last != "timeout" && last != "timeout_at" {
            return None;
        }
        match segs.as_slice() {
            [a, b, _] if a == "tokio" && b == "time" => Some(true),
            [a, _] if a == "time" => Some(false),
            [_] if self.imports.imports_timeout => Some(false),
            _ => None,
        }
    }
}

impl<'ast> Visit<'ast> for CancelAuditVisitor<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !self.options.include_tests && is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if !self.options.include_tests && (is_cfg_test(&node.attrs) || is_test_fn(&node.attrs)) {
            return;
        }
        let prev_async = self.in_async_fn;
        let prev_loop = self.loop_depth;
        self.in_async_fn = node.sig.asyncness.is_some();
        self.loop_depth = 0;
        self.scopes.push(FnScope::new());

        visit::visit_item_fn(self, node);

        self.scopes.pop();
        self.loop_depth = prev_loop;
        self.in_async_fn = prev_async;
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if !self.options.include_tests && (is_cfg_test(&node.attrs) || is_test_fn(&node.attrs)) {
            return;
        }
        let prev_async = self.in_async_fn;
        let prev_loop = self.loop_depth;
        self.in_async_fn = node.sig.asyncness.is_some();
        self.loop_depth = 0;
        self.scopes.push(FnScope::new());

        visit::visit_impl_item_fn(self, node);

        self.scopes.pop();
        self.loop_depth = prev_loop;
        self.in_async_fn = prev_async;
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if !self.options.include_tests && (is_cfg_test(&node.attrs) || is_test_fn(&node.attrs)) {
            return;
        }
        let prev_async = self.in_async_fn;
        let prev_loop = self.loop_depth;
        self.in_async_fn = node.sig.asyncness.is_some();
        self.loop_depth = 0;
        self.scopes.push(FnScope::new());

        visit::visit_trait_item_fn(self, node);

        self.scopes.pop();
        self.loop_depth = prev_loop;
        self.in_async_fn = prev_async;
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        let prev_async = self.in_async_fn;
        let prev_loop = self.loop_depth;
        self.in_async_fn = true;
        self.loop_depth = 0;
        self.scopes.push(FnScope::new());

        visit::visit_expr_async(self, node);

        self.scopes.pop();
        self.loop_depth = prev_loop;
        self.in_async_fn = prev_async;
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        let prev_async = self.in_async_fn;
        let prev_loop = self.loop_depth;
        if node.asyncness.is_some() {
            self.in_async_fn = true;
        }
        self.loop_depth = 0;
        self.scopes.push(FnScope::new());

        visit::visit_expr_closure(self, node);

        self.scopes.pop();
        self.loop_depth = prev_loop;
        self.in_async_fn = prev_async;
    }

    fn visit_expr_loop(&mut self, node: &'ast ExprLoop) {
        self.loop_depth += 1;
        visit::visit_expr_loop(self, node);
        self.loop_depth -= 1;
    }

    fn visit_expr_while(&mut self, node: &'ast ExprWhile) {
        self.loop_depth += 1;
        visit::visit_expr_while(self, node);
        self.loop_depth -= 1;
    }

    fn visit_expr_for_loop(&mut self, node: &'ast ExprForLoop) {
        self.loop_depth += 1;
        visit::visit_expr_for_loop(self, node);
        self.loop_depth -= 1;
    }

    fn visit_local(&mut self, node: &'ast Local) {
        let loop_depth = self.loop_depth;
        self.current_scope_mut().record_local(node, loop_depth);
        visit::visit_local(self, node);
    }

    fn visit_stmt_macro(&mut self, node: &'ast syn::StmtMacro) {
        if !self.handle_macro(&node.mac) {
            visit::visit_stmt_macro(self, node);
        }
    }

    fn visit_expr_macro(&mut self, node: &'ast ExprMacro) {
        if !self.handle_macro(&node.mac) {
            visit::visit_expr_macro(self, node);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Some(explicit_tokio) = self.is_timeout_call(node) {
            visit::visit_expr(self, &node.args[0]);
            let call_line = node.func.span().start().line;
            let arg_line = node.args[1].span().start().line;
            let mut visited = HashSet::new();
            self.inspect_raced_expr(
                &node.args[1],
                AuditContext::TimeoutFuture,
                explicit_tokio,
                &[call_line, arg_line],
                &mut visited,
            );
            return;
        }
        visit::visit_expr_call(self, node);
    }
}

fn effective_severity(rule: &RuleEntry, context: AuditContext) -> Severity {
    if rule.category == RuleCategory::Fairness {
        match context {
            AuditContext::LoopSelectBranch | AuditContext::LoopFuturesSelectBranch => {
                Severity::Warning
            }
            AuditContext::SelectBranch
            | AuditContext::FuturesSelectBranch
            | AuditContext::TryJoinBranch
            | AuditContext::TimeoutFuture => Severity::Info,
        }
    } else {
        rule.default_severity
    }
}

fn is_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

fn is_test_fn(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || attr
                .path()
                .segments
                .last()
                .is_some_and(|s| s.ident == "test")
    })
}
