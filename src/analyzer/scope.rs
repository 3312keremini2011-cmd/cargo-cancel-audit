use std::collections::HashMap;

use syn::parse::{Parse, ParseStream};
use syn::{Expr, File, Ident, Item, Local, LocalInit, Pat, Token, UseTree};

#[derive(Debug, Clone, Default)]
pub struct FileImports {
    pub uses_tokio: bool,
    pub imports_select: bool,
    pub imports_try_join: bool,
    pub imports_futures_select: bool,
    pub imports_timeout: bool,
    pub imports_mpsc: bool,
    pub imports_io_copy: bool,
    pub imports_barrier: bool,
}

impl FileImports {
    pub fn from_file(file: &File) -> Self {
        let mut imports = Self::default();
        imports.scan_items(&file.items);
        imports
    }

    fn scan_items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Use(item_use) => {
                    let mut prefix = Vec::new();
                    self.walk_use_tree(&item_use.tree, &mut prefix);
                }
                Item::ExternCrate(ec) => {
                    if ec.ident == "tokio" {
                        self.uses_tokio = true;
                    }
                }
                Item::Mod(item_mod) => {
                    if let Some((_, inner_items)) = &item_mod.content {
                        self.scan_items(inner_items);
                    }
                }
                _ => {}
            }
        }
    }

    fn walk_use_tree(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(path) => {
                let seg = path.ident.to_string();
                if prefix.is_empty() && seg == "tokio" {
                    self.uses_tokio = true;
                }
                prefix.push(seg);
                self.walk_use_tree(&path.tree, prefix);
                prefix.pop();
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.walk_use_tree(item, prefix);
                }
            }
            UseTree::Glob(_) => {
                if is_tokio_prefix(prefix) {
                    self.uses_tokio = true;
                    match prefix.as_slice() {
                        [a] if a == "tokio" => {
                            self.imports_select = true;
                            self.imports_try_join = true;
                        }
                        [a, b] if a == "tokio" && b == "time" => {
                            self.imports_timeout = true;
                        }
                        [a, b] if a == "tokio" && b == "sync" => {
                            self.imports_mpsc = true;
                            self.imports_barrier = true;
                        }
                        [a, b] if a == "tokio" && b == "io" => {
                            self.imports_io_copy = true;
                        }
                        _ => {}
                    }
                } else if is_futures_prefix(prefix) {
                    match prefix.as_slice() {
                        [a] if a == "futures" || a == "futures_util" => {
                            self.imports_futures_select = true;
                            self.imports_try_join = true;
                        }
                        _ => {}
                    }
                }
            }
            UseTree::Name(name) => {
                let ident = name.ident.to_string();
                self.record_leaf(prefix, &ident, None);
            }
            UseTree::Rename(rename) => {
                let orig = rename.ident.to_string();
                let alias = rename.rename.to_string();
                self.record_leaf(prefix, &orig, Some(&alias));
            }
        }
    }

    fn record_leaf(&mut self, prefix: &[String], orig: &str, alias: Option<&str>) {
        if is_futures_prefix(prefix) {
            if matches!(orig, "select" | "select_biased") && alias.is_none() {
                self.imports_futures_select = true;
            } else if orig == "try_join" && alias.is_none() {
                self.imports_try_join = true;
            }
            return;
        }
        if prefix.is_empty() && orig == "tokio" {
            self.uses_tokio = true;
            return;
        }
        if !is_tokio_prefix(prefix) {
            return;
        }
        self.uses_tokio = true;

        match (prefix, orig) {
            ([a], "select") if a == "tokio" && alias.is_none() => {
                self.imports_select = true;
            }
            ([a], "try_join") if a == "tokio" && alias.is_none() => {
                self.imports_try_join = true;
            }
            ([a, b], "timeout" | "timeout_at")
                if a == "tokio" && b == "time" && alias.is_none() =>
            {
                self.imports_timeout = true;
            }
            ([a, b], "mpsc") if a == "tokio" && b == "sync" => {
                self.imports_mpsc = true;
            }
            ([a, b], "Barrier") if a == "tokio" && b == "sync" => {
                self.imports_barrier = true;
            }
            ([a, b, c], _) if a == "tokio" && b == "sync" && c == "mpsc" => {
                self.imports_mpsc = true;
            }
            (
                [a, b],
                "copy" | "copy_buf" | "copy_bidirectional" | "copy_bidirectional_with_sizes",
            ) if a == "tokio" && b == "io" && alias.is_none() => {
                self.imports_io_copy = true;
            }
            _ => {}
        }
    }
}

fn is_tokio_prefix(prefix: &[String]) -> bool {
    prefix.first().is_some_and(|s| s == "tokio")
}

fn is_futures_prefix(prefix: &[String]) -> bool {
    prefix
        .first()
        .is_some_and(|s| s == "futures" || s == "futures_util")
}

#[derive(Debug, Clone)]
pub struct BindingInfo {
    pub init_expr: Expr,
    pub loop_depth: usize,
    pub is_pinned: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FnScope {
    bindings: HashMap<String, BindingInfo>,
}

impl FnScope {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_let(&mut self, ident: String, init_expr: Expr, loop_depth: usize) {
        self.bindings.insert(
            ident,
            BindingInfo {
                init_expr,
                loop_depth,
                is_pinned: false,
            },
        );
    }

    pub fn record_local(&mut self, local: &Local, loop_depth: usize) {
        let Some(LocalInit { expr, .. }) = &local.init else {
            return;
        };
        if let Some(ident) = extract_simple_pat_ident(&local.pat) {
            let is_box_pin = is_box_pin_call(expr);
            self.bindings.insert(
                ident,
                BindingInfo {
                    init_expr: (**expr).clone(),
                    loop_depth,
                    is_pinned: is_box_pin,
                },
            );
        }
    }

    pub fn mark_pinned(&mut self, ident: &str) {
        if let Some(binding) = self.bindings.get_mut(ident) {
            binding.is_pinned = true;
        }
    }

    pub fn handle_pin_macro(&mut self, mac: &syn::Macro, loop_depth: usize) -> bool {
        if !is_pin_macro_path(&mac.path) {
            return false;
        }

        // Support `tokio::pin!(a, b);` and `tokio::pin!(let fut = expr;);`
        if let Ok(parsed) = syn::parse2::<PinMacroBody>(mac.tokens.clone()) {
            for entry in parsed.entries {
                match entry {
                    PinEntry::Ident(ident) => self.mark_pinned(&ident.to_string()),
                    PinEntry::LetBinding { ident, expr } => {
                        self.bindings.insert(
                            ident.to_string(),
                            BindingInfo {
                                init_expr: *expr,
                                loop_depth,
                                is_pinned: true,
                            },
                        );
                    }
                }
            }
        }
        true
    }

    pub fn resolve_ident(&self, ident: &str) -> Option<&BindingInfo> {
        self.bindings.get(ident)
    }

    /// Returns `true` for `&mut fut` or `fut.as_mut()` when `fut` was bound
    /// strictly outside the current enclosing loop (`binding.loop_depth < current_loop_depth`).
    pub fn is_safe_resumable_ref(&self, expr: &Expr, current_loop_depth: usize) -> bool {
        let Some(ident) = extract_mut_ref_ident(expr) else {
            return false;
        };
        let Some(binding) = self.bindings.get(&ident.to_string()) else {
            return false;
        };
        binding.loop_depth < current_loop_depth
    }
}

pub fn is_pin_macro_path(path: &syn::Path) -> bool {
    let len = path.segments.len();
    if len == 0 {
        return false;
    }
    let last = &path.segments[len - 1].ident;
    if last != "pin" {
        return false;
    }
    if len == 1 {
        return true;
    }
    let prev = &path.segments[len - 2].ident;
    prev == "tokio" || prev == "pin"
}

fn extract_simple_pat_ident(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Ident(pi) => Some(pi.ident.to_string()),
        Pat::Type(pt) => extract_simple_pat_ident(&pt.pat),
        Pat::Paren(pp) => extract_simple_pat_ident(&pp.pat),
        _ => None,
    }
}

fn is_box_pin_call(expr: &Expr) -> bool {
    let Expr::Call(call) = expr else {
        return false;
    };
    let Expr::Path(ep) = &*call.func else {
        return false;
    };
    let segs: Vec<_> = ep
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    matches!(
        segs.as_slice(),
        [a, b] if (a == "Box" || a == "Pin") && (b == "pin" || b == "new")
    )
}

fn extract_mut_ref_ident(expr: &Expr) -> Option<&Ident> {
    match expr {
        Expr::Paren(p) => extract_mut_ref_ident(&p.expr),
        Expr::Group(g) => extract_mut_ref_ident(&g.expr),
        Expr::Reference(r) if r.mutability.is_some() => match &*r.expr {
            Expr::Path(p) => p.path.get_ident(),
            _ => None,
        },
        Expr::MethodCall(mc) if mc.method == "as_mut" && mc.args.is_empty() => {
            match &*mc.receiver {
                Expr::Path(p) => p.path.get_ident(),
                _ => None,
            }
        }
        _ => None,
    }
}

enum PinEntry {
    Ident(Ident),
    LetBinding { ident: Ident, expr: Box<Expr> },
}

struct PinMacroBody {
    entries: Vec<PinEntry>,
}

impl Parse for PinMacroBody {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut entries = Vec::new();
        while !input.is_empty() {
            if input.peek(Token![let]) {
                let _: Token![let] = input.parse()?;
                if input.peek(Token![mut]) {
                    let _: Token![mut] = input.parse()?;
                }
                let ident: Ident = input.parse()?;
                let _: Token![=] = input.parse()?;
                let expr: Expr = input.parse()?;
                if input.peek(Token![;]) {
                    let _: Token![;] = input.parse()?;
                }
                entries.push(PinEntry::LetBinding {
                    ident,
                    expr: Box::new(expr),
                });
            } else {
                let ident: Ident = input.parse()?;
                if input.peek(Token![,]) {
                    let _: Token![,] = input.parse()?;
                }
                entries.push(PinEntry::Ident(ident));
            }
        }
        Ok(PinMacroBody { entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detects_tokio_imports() {
        let file: File = syn::parse_str(
            r#"
            use tokio::{select, io::{copy, AsyncReadExt}};
            use tokio::time::timeout;
            use tokio::sync::mpsc::Sender;
            "#,
        )
        .unwrap();

        let imports = FileImports::from_file(&file);
        assert!(imports.uses_tokio);
        assert!(imports.imports_select);
        assert!(imports.imports_timeout);
        assert!(imports.imports_mpsc);
        assert!(imports.imports_io_copy);
    }

    #[test]
    fn test_tracks_let_binding_and_pin_macro() {
        let mut scope = FnScope::new();
        let init: Expr = syn::parse_str("reader.read_exact(&mut buf)").unwrap();
        scope.record_let("fut".to_string(), init, 0);

        let mac: syn::Macro = syn::parse_str("tokio::pin!(fut)").unwrap();
        assert!(scope.handle_pin_macro(&mac, 0));
        assert!(scope.resolve_ident("fut").unwrap().is_pinned);

        let mac_let: syn::Macro =
            syn::parse_str("tokio::pin! { let fut2 = reader.read_exact(&mut buf); }").unwrap();
        assert!(scope.handle_pin_macro(&mac_let, 0));
        assert!(scope.resolve_ident("fut2").unwrap().is_pinned);
    }

    #[test]
    fn test_mut_ref_outside_loop_is_safe_resumable() {
        let mut scope = FnScope::new();
        let init: Expr = syn::parse_str("reader.read_exact(&mut buf)").unwrap();
        scope.record_let("fut".to_string(), init, 0);
        scope.mark_pinned("fut");

        let ref_expr: Expr = syn::parse_str("&mut fut").unwrap();
        let as_mut_expr: Expr = syn::parse_str("fut.as_mut()").unwrap();

        assert!(scope.is_safe_resumable_ref(&ref_expr, 1));
        assert!(scope.is_safe_resumable_ref(&as_mut_expr, 1));
    }

    #[test]
    fn test_mut_ref_created_inside_same_loop_is_not_safe() {
        let mut scope = FnScope::new();
        let init: Expr = syn::parse_str("reader.read_exact(&mut buf)").unwrap();
        scope.record_let("fut".to_string(), init, 1);
        scope.mark_pinned("fut");

        let ref_expr: Expr = syn::parse_str("&mut fut").unwrap();
        assert!(!scope.is_safe_resumable_ref(&ref_expr, 1));
    }

    #[test]
    fn test_by_value_move_outside_loop_is_not_safe() {
        let mut scope = FnScope::new();
        let init: Expr = syn::parse_str("reader.read_exact(&mut buf)").unwrap();
        scope.record_let("fut".to_string(), init, 0);

        let move_expr: Expr = syn::parse_str("fut").unwrap();
        assert!(!scope.is_safe_resumable_ref(&move_expr, 1));
    }
}
