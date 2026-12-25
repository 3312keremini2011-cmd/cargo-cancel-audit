use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream};
use syn::{Block, Expr, ExprBlock, Ident, Pat, Token};

#[derive(Debug, Clone)]
pub struct FuturesSelectMacro {
    pub branches: Vec<FuturesSelectBranch>,
    pub complete_branch: Option<Expr>,
    pub default_branch: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct FuturesSelectBranch {
    pub pat: Pat,
    pub future_expr: Expr,
    pub handler: Expr,
}

pub fn parse_futures_select_macro(tokens: TokenStream) -> syn::Result<FuturesSelectMacro> {
    syn::parse2(tokens)
}

pub fn is_futures_select_macro_path(path: &syn::Path, imported_futures_select: bool) -> bool {
    let len = path.segments.len();
    if len == 0 {
        return false;
    }
    let last = &path.segments[len - 1].ident;
    if last != "select" && last != "select_biased" {
        return false;
    }
    if len == 1 {
        return last == "select_biased" || imported_futures_select;
    }
    let prev = &path.segments[len - 2].ident;
    prev == "futures" || prev == "futures_util"
}

fn parse_handler(input: ParseStream<'_>) -> syn::Result<Expr> {
    if input.peek(syn::token::Brace) {
        let block: Block = input.parse()?;
        if input.peek(Token![,]) {
            let _: Token![,] = input.parse()?;
        }
        Ok(Expr::Block(ExprBlock {
            attrs: Vec::new(),
            label: None,
            block,
        }))
    } else {
        let expr: Expr = input.parse()?;
        if input.peek(Token![,]) {
            let _: Token![,] = input.parse()?;
        } else if !input.is_empty() {
            return Err(input.error("expected `,` after non-block futures::select! handler"));
        }
        Ok(expr)
    }
}

impl Parse for FuturesSelectMacro {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut branches = Vec::new();
        let mut complete_branch = None;
        let mut default_branch = None;

        while !input.is_empty() {
            if input.peek(Ident) && input.peek2(Token![=>]) {
                let fork = input.fork();
                let ident: Ident = fork.parse()?;
                if ident == "complete" {
                    let _: Ident = input.parse()?;
                    let _: Token![=>] = input.parse()?;
                    complete_branch = Some(parse_handler(input)?);
                    continue;
                }
                if ident == "default" {
                    let _: Ident = input.parse()?;
                    let _: Token![=>] = input.parse()?;
                    default_branch = Some(parse_handler(input)?);
                    continue;
                }
            }

            let pat = Pat::parse_multi_with_leading_vert(input)?;
            let _: Token![=] = input.parse()?;
            let future_expr: Expr = input.parse()?;
            let _: Token![=>] = input.parse()?;
            let handler = parse_handler(input)?;

            branches.push(FuturesSelectBranch {
                pat,
                future_expr,
                handler,
            });
        }

        Ok(FuturesSelectMacro {
            branches,
            complete_branch,
            default_branch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(code: &str) -> syn::Result<FuturesSelectMacro> {
        parse_futures_select_macro(code.parse()?)
    }

    #[test]
    fn test_parse_futures_select_with_complete_and_default() {
        let parsed = parse(
            r#"
            res = reader.read_exact(&mut buf) => {
                handle(res);
            }
            _ = rx.next() => tick(),
            complete => break,
            default => {
                idle();
            }
            "#,
        )
        .unwrap();

        assert_eq!(parsed.branches.len(), 2);
        assert!(parsed.complete_branch.is_some());
        assert!(parsed.default_branch.is_some());
    }

    #[test]
    fn test_is_futures_select_macro_path() {
        let fs: syn::Path = syn::parse_str("futures::select").unwrap();
        let fsb: syn::Path = syn::parse_str("futures::select_biased").unwrap();
        let fus: syn::Path = syn::parse_str("futures_util::select").unwrap();
        let bare_sb: syn::Path = syn::parse_str("select_biased").unwrap();
        let bare_s: syn::Path = syn::parse_str("select").unwrap();
        let tokio_s: syn::Path = syn::parse_str("tokio::select").unwrap();

        assert!(is_futures_select_macro_path(&fs, false));
        assert!(is_futures_select_macro_path(&fsb, false));
        assert!(is_futures_select_macro_path(&fus, false));
        assert!(is_futures_select_macro_path(&bare_sb, false));
        assert!(is_futures_select_macro_path(&bare_s, true));
        assert!(!is_futures_select_macro_path(&bare_s, false));
        assert!(!is_futures_select_macro_path(&tokio_s, true));
    }
}
