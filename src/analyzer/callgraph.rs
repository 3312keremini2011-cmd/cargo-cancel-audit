use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprAwait, ExprCall, ExprMethodCall, ImplItemFn, ItemFn, ItemMod, Signature,
};

use crate::analyzer::ParsedFile;
use crate::analyzer::scope::FileImports;
use crate::analyzer::suppression::SuppressionMap;
use crate::model::{RuleCategory, RuleEntry};
use crate::rules::RuleRegistry;

const AMBIGUOUS_METHOD_NAMES: &[&str] = &[
    "run", "call", "poll", "handle", "next", "read", "write", "send", "recv", "lock", "wait",
    "flush", "close", "shutdown", "drop", "fmt", "clone", "default", "new", "from", "into", "get",
    "set", "start", "stop", "process", "execute",
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FnKey {
    pub name: String,
    pub arity: usize,
    pub is_method: bool,
}

#[derive(Debug, Clone)]
pub struct DirectRuleHit {
    pub rule: RuleEntry,
    pub explicit_tokio_path: bool,
    pub line: usize,
    pub file: PathBuf,
    pub imports_barrier: bool,
    pub imports_mpsc: bool,
    pub uses_tokio: bool,
    pub has_tokio_dep: bool,
}

#[derive(Debug, Clone)]
struct AsyncFnDef {
    key: FnKey,
    file: PathBuf,
    direct_hits: Vec<DirectRuleHit>,
    callees: Vec<FnKey>,
}

#[derive(Debug, Clone)]
pub struct TransitiveHit {
    pub rule: RuleEntry,
    pub chain: Vec<String>,
    pub explicit_tokio_path: bool,
    pub imports_barrier: bool,
    pub imports_mpsc: bool,
    pub uses_tokio: bool,
    pub has_tokio_dep: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CallGraph {
    defs_by_key: HashMap<FnKey, Vec<AsyncFnDef>>,
}

impl CallGraph {
    pub fn build(files: &[ParsedFile], registry: &RuleRegistry, include_tests: bool) -> Self {
        let mut defs_by_key: HashMap<FnKey, Vec<AsyncFnDef>> = HashMap::new();

        for pf in files {
            let Some(ast) = &pf.ast else {
                continue;
            };
            let mut indexer = FnIndexer {
                file: &pf.path,
                has_tokio_dep: pf.has_tokio_dep,
                imports: &pf.imports,
                suppressions: &pf.suppressions,
                registry,
                include_tests,
                defs: Vec::new(),
            };
            visit::visit_file(&mut indexer, ast);
            for def in indexer.defs {
                defs_by_key.entry(def.key.clone()).or_default().push(def);
            }
        }

        Self { defs_by_key }
    }

    pub fn resolve_call(
        &self,
        key: &FnKey,
        caller_file: &Path,
        max_depth: usize,
    ) -> Vec<TransitiveHit> {
        if max_depth == 0 {
            return Vec::new();
        }
        let mut visited = HashSet::new();
        let mut results = Vec::new();
        let mut seen_rules = HashSet::new();
        let mut chain = Vec::new();

        self.dfs(
            key,
            caller_file,
            max_depth,
            &mut visited,
            &mut chain,
            &mut seen_rules,
            &mut results,
        );

        results
    }

    fn select_def<'a>(&'a self, key: &FnKey, caller_file: &Path) -> Option<&'a AsyncFnDef> {
        let defs = self.defs_by_key.get(key)?;
        if defs.is_empty() {
            return None;
        }

        // First prefer an unambiguous definition in the caller's own file.
        let local: Vec<&AsyncFnDef> = defs.iter().filter(|d| d.file == caller_file).collect();
        if local.len() == 1 {
            return Some(local[0]);
        }
        if local.len() > 1 {
            return None;
        }

        // Never propagate generic method names across files.
        if key.is_method && AMBIGUOUS_METHOD_NAMES.contains(&key.name.as_str()) {
            return None;
        }

        // Unambiguous single definition across the crate/workspace.
        if defs.len() == 1 {
            return Some(&defs[0]);
        }

        // Multiple definitions across different files: refuse to guess to avoid false positives.
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        &self,
        key: &FnKey,
        caller_file: &Path,
        remaining_depth: usize,
        visited: &mut HashSet<FnKey>,
        chain: &mut Vec<String>,
        seen_rules: &mut HashSet<String>,
        results: &mut Vec<TransitiveHit>,
    ) {
        if remaining_depth == 0 || !visited.insert(key.clone()) {
            return;
        }

        if let Some(def) = self.select_def(key, caller_file) {
            chain.push(def.key.name.clone());

            for hit in &def.direct_hits {
                // Only propagate data-loss and partial-progress rules transitively;
                // fairness warnings on internal helpers inside one-shot/nested awaits are noisy.
                if hit.rule.category == RuleCategory::Fairness {
                    continue;
                }
                if seen_rules.insert(hit.rule.id.clone()) {
                    let mut full_chain = chain.clone();
                    full_chain.push(hit.rule.symbol.clone());
                    results.push(TransitiveHit {
                        rule: hit.rule.clone(),
                        chain: full_chain,
                        explicit_tokio_path: hit.explicit_tokio_path,
                        imports_barrier: hit.imports_barrier,
                        imports_mpsc: hit.imports_mpsc,
                        uses_tokio: hit.uses_tokio,
                        has_tokio_dep: hit.has_tokio_dep,
                    });
                }
            }

            if remaining_depth > 1 {
                for callee in &def.callees {
                    self.dfs(
                        callee,
                        &def.file,
                        remaining_depth - 1,
                        visited,
                        chain,
                        seen_rules,
                        results,
                    );
                }
            }

            chain.pop();
        }

        visited.remove(key);
    }
}

struct FnIndexer<'a> {
    file: &'a Path,
    has_tokio_dep: bool,
    imports: &'a FileImports,
    suppressions: &'a SuppressionMap,
    registry: &'a RuleRegistry,
    include_tests: bool,
    defs: Vec<AsyncFnDef>,
}

impl<'a> FnIndexer<'a> {
    fn index_async_fn(&mut self, sig: &Signature, block: &syn::Block) {
        if sig.asyncness.is_none() {
            return;
        }
        let is_method = sig.receiver().is_some();
        let arity = sig
            .inputs
            .iter()
            .filter(|arg| matches!(arg, syn::FnArg::Typed(_)))
            .count();
        let key = FnKey {
            name: sig.ident.to_string(),
            arity,
            is_method,
        };

        let mut body_scanner = BodyAwaitScanner {
            file: self.file,
            has_tokio_dep: self.has_tokio_dep,
            imports: self.imports,
            suppressions: self.suppressions,
            registry: self.registry,
            direct_hits: Vec::new(),
            callees: Vec::new(),
        };
        visit::visit_block(&mut body_scanner, block);

        self.defs.push(AsyncFnDef {
            key,
            file: self.file.to_path_buf(),
            direct_hits: body_scanner.direct_hits,
            callees: body_scanner.callees,
        });
    }
}

impl<'ast> Visit<'ast> for FnIndexer<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !self.include_tests && is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if !self.include_tests && (is_cfg_test(&node.attrs) || is_test_fn(&node.attrs)) {
            return;
        }
        self.index_async_fn(&node.sig, &node.block);
        // Also visit nested items inside the function if any.
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if !self.include_tests && (is_cfg_test(&node.attrs) || is_test_fn(&node.attrs)) {
            return;
        }
        self.index_async_fn(&node.sig, &node.block);
        visit::visit_impl_item_fn(self, node);
    }
}

struct BodyAwaitScanner<'a> {
    file: &'a Path,
    has_tokio_dep: bool,
    imports: &'a FileImports,
    suppressions: &'a SuppressionMap,
    registry: &'a RuleRegistry,
    direct_hits: Vec<DirectRuleHit>,
    callees: Vec<FnKey>,
}

impl<'a> BodyAwaitScanner<'a> {
    fn inspect_awaited_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::MethodCall(mc) => {
                let name = mc.method.to_string();
                let arity = mc.args.len();
                let line = mc.method.span().start().line;
                if let Some(rule) = self.registry.match_method(&name, arity).cloned() {
                    if !self.suppressions.is_suppressed(line, &rule.id) {
                        self.direct_hits.push(DirectRuleHit {
                            rule,
                            explicit_tokio_path: false,
                            line,
                            file: self.file.to_path_buf(),
                            imports_barrier: self.imports.imports_barrier,
                            imports_mpsc: self.imports.imports_mpsc,
                            uses_tokio: self.imports.uses_tokio,
                            has_tokio_dep: self.has_tokio_dep,
                        });
                    }
                } else {
                    self.callees.push(FnKey {
                        name,
                        arity,
                        is_method: true,
                    });
                }
            }
            Expr::Call(call) => self.inspect_awaited_call(call),
            Expr::Paren(p) => self.inspect_awaited_expr(&p.expr),
            Expr::Group(g) => self.inspect_awaited_expr(&g.expr),
            Expr::Try(t) => self.inspect_awaited_expr(&t.expr),
            _ => {}
        }
    }

    fn inspect_awaited_call(&mut self, call: &ExprCall) {
        let Expr::Path(ep) = &*call.func else {
            return;
        };
        let segs: Vec<String> = ep
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let line = ep.path.span().start().line;

        let qualified_io = matches!(segs.as_slice(), [a, b, _] if a == "tokio" && b == "io")
            || matches!(segs.as_slice(), [a, _] if a == "io");
        let bare_imported = segs.len() == 1 && self.imports.imports_io_copy;

        if (qualified_io || bare_imported)
            && let Some(rule) = self.registry.match_free_fn(&segs, call.args.len()).cloned()
        {
            if !self.suppressions.is_suppressed(line, &rule.id) {
                self.direct_hits.push(DirectRuleHit {
                    rule,
                    explicit_tokio_path: segs.first().is_some_and(|s| s == "tokio"),
                    line,
                    file: self.file.to_path_buf(),
                    imports_barrier: self.imports.imports_barrier,
                    imports_mpsc: self.imports.imports_mpsc,
                    uses_tokio: self.imports.uses_tokio,
                    has_tokio_dep: self.has_tokio_dep,
                });
            }
            return;
        }

        if let Some(last) = segs.last() {
            // Skip obvious `Self::` / `Type::` constructors if not awaited directly —
            // here it IS awaited, so record as a free/assoc fn key.
            self.callees.push(FnKey {
                name: last.clone(),
                arity: call.args.len(),
                is_method: false,
            });
        }
    }
}

impl<'ast> Visit<'ast> for BodyAwaitScanner<'_> {
    fn visit_expr_await(&mut self, node: &'ast ExprAwait) {
        self.inspect_awaited_expr(&node.base);
        visit::visit_expr_await(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        visit::visit_expr_method_call(self, node);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyzer::{AnalyzeOptions, analyze_workspace_files, parse_file_for_audit};
    use crate::model::{Confidence, Severity};

    fn default_opts(has_tokio_dep: bool, max_depth: usize) -> AnalyzeOptions {
        AnalyzeOptions {
            has_tokio_dep,
            include_tests: false,
            min_confidence: Confidence::Medium,
            min_severity: Severity::Warning,
            max_depth,
            disabled_rules: HashSet::new(),
        }
    }

    #[test]
    fn test_same_file_1_hop_transitive_hit() {
        let src = r#"
            use tokio::io::AsyncReadExt;

            async fn read_header<R: AsyncReadExt + Unpin>(r: &mut R, buf: &mut [u8]) {
                r.read_exact(buf).await.unwrap();
            }

            pub async fn serve<R: AsyncReadExt + Unpin>(r: &mut R) {
                let mut buf = [0u8; 8];
                tokio::select! {
                    _ = read_header(r, &mut buf) => {}
                }
            }
        "#;
        let registry = RuleRegistry::default_builtin();
        let pf = parse_file_for_audit(PathBuf::from("a.rs"), src.to_string(), true);
        let (findings, warnings) =
            analyze_workspace_files(&[pf], &registry, |f| default_opts(f.has_tokio_dep, 2));
        assert!(warnings.is_empty());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "CA001");
        assert_eq!(
            findings[0].call_chain,
            vec!["read_header", "AsyncReadExt::read_exact"]
        );
    }

    #[test]
    fn test_cross_file_2_hop_transitive_hit() {
        let conn = r#"
            use tokio::io::AsyncReadExt;

            pub struct Conn<R>(pub R);
            impl<R: AsyncReadExt + Unpin> Conn<R> {
                pub async fn read_raw_header(&mut self, buf: &mut [u8]) {
                    self.0.read_exact(buf).await.unwrap();
                }
                pub async fn read_packet(&mut self) {
                    let mut hdr = [0u8; 4];
                    self.read_raw_header(&mut hdr).await;
                }
            }
        "#;
        let srv = r#"
            use tokio::select;
            use crate::conn::Conn;

            pub async fn run_srv<R: tokio::io::AsyncReadExt + Unpin>(c: &mut Conn<R>) {
                select! {
                    _ = c.read_packet() => {}
                }
            }
        "#;
        let registry = RuleRegistry::default_builtin();
        let files = vec![
            parse_file_for_audit(PathBuf::from("conn.rs"), conn.to_string(), true),
            parse_file_for_audit(PathBuf::from("srv.rs"), srv.to_string(), true),
        ];
        let (findings, _) =
            analyze_workspace_files(&files, &registry, |f| default_opts(f.has_tokio_dep, 2));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_id, "CA001");
        assert_eq!(
            findings[0].call_chain,
            vec!["read_packet", "read_raw_header", "AsyncReadExt::read_exact"]
        );

        // max_depth = 0 disables call-graph resolution.
        let (none, _) =
            analyze_workspace_files(&files, &registry, |f| default_opts(f.has_tokio_dep, 0));
        assert!(none.is_empty());
    }

    #[test]
    fn test_safe_helper_and_recursive_cycle_and_ambiguous_method() {
        let safe = r#"
            use tokio::io::AsyncReadExt;
            pub async fn read_safe<R: AsyncReadExt + Unpin>(r: &mut R, buf: &mut Vec<u8>) {
                r.read_buf(buf).await.unwrap();
            }
            pub async fn loop_rec(n: usize) {
                if n > 0 { loop_rec(n - 1).await; }
            }
            pub async fn caller<R: AsyncReadExt + Unpin>(r: &mut R, mut buf: Vec<u8>) {
                tokio::select! {
                    _ = read_safe(r, &mut buf) => {}
                    _ = loop_rec(3) => {}
                    _ = obj.load_item() => {}
                }
            }
        "#;
        let def_a = r#"
            use tokio::io::AsyncReadExt;
            pub struct A<R>(R);
            impl<R: AsyncReadExt + Unpin> A<R> {
                pub async fn load_item(&mut self) {
                    let mut b = [0u8; 4];
                    self.0.read_exact(&mut b).await.unwrap();
                }
            }
        "#;
        let def_b = r#"
            pub struct B;
            impl B {
                pub async fn load_item(&mut self) {}
            }
        "#;
        let registry = RuleRegistry::default_builtin();
        let files = vec![
            parse_file_for_audit(PathBuf::from("caller.rs"), safe.to_string(), true),
            parse_file_for_audit(PathBuf::from("a.rs"), def_a.to_string(), true),
            parse_file_for_audit(PathBuf::from("b.rs"), def_b.to_string(), true),
        ];
        let (findings, warnings) =
            analyze_workspace_files(&files, &registry, |f| default_opts(f.has_tokio_dep, 3));
        assert!(warnings.is_empty());
        assert!(
            findings.is_empty(),
            "expected zero false positives for safe/cyclic/ambiguous helpers, got: {findings:#?}"
        );
    }
}
