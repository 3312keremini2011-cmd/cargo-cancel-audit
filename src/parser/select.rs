use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream};
use syn::{Block, Expr, ExprBlock, Ident, Pat, Token};

#[derive(Debug, Clone)]
pub struct SelectMacro {
    pub biased: bool,
    pub branches: Vec<SelectBranch>,
    pub else_branch: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct SelectBranch {
    pub pat: Pat,
    pub future_expr: Expr,
    pub guard: Option<Expr>,
    pub handler: Expr,
}

pub fn parse_select_macro(tokens: TokenStream) -> syn::Result<SelectMacro> {
    syn::parse2(tokens)
}

pub fn is_select_macro_path(path: &syn::Path, imported_select: bool) -> bool {
    let len = path.segments.len();
    if len == 0 {
        return false;
    }
    let last = &path.segments[len - 1].ident;
    if last != "select" {
        return false;
    }
    if len == 1 {
        return imported_select;
    }
    let prev = &path.segments[len - 2].ident;
    prev == "tokio"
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
            return Err(input.error("expected `,` after non-block select! branch handler"));
        }
        Ok(expr)
    }
}

impl Parse for SelectMacro {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut biased = false;
        if input.peek(Ident) && input.peek2(Token![;]) {
            let fork = input.fork();
            let ident: Ident = fork.parse()?;
            if ident == "biased" {
                let _: Ident = input.parse()?;
                let _: Token![;] = input.parse()?;
                biased = true;
            }
        }

        let mut branches = Vec::new();
        let mut else_branch = None;

        while !input.is_empty() {
            if input.peek(Token![else]) {
                let _: Token![else] = input.parse()?;
                let _: Token![=>] = input.parse()?;
                let handler = parse_handler(input)?;
                else_branch = Some(handler);
                if !input.is_empty() {
                    return Err(input.error("unexpected tokens after `else =>` branch"));
                }
                break;
            }

            let pat = Pat::parse_multi_with_leading_vert(input)?;
            let _: Token![=] = input.parse()?;
            let future_expr: Expr = input.parse()?;

            let guard = if input.peek(Token![,]) && input.peek2(Token![if]) {
                let _: Token![,] = input.parse()?;
                let _: Token![if] = input.parse()?;
                Some(input.parse::<Expr>()?)
            } else {
                None
            };

            let _: Token![=>] = input.parse()?;
            let handler = parse_handler(input)?;

            branches.push(SelectBranch {
                pat,
                future_expr,
                guard,
                handler,
            });
        }

        Ok(SelectMacro {
            biased,
            branches,
            else_branch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(code: &str) -> syn::Result<SelectMacro> {
        let ts: TokenStream = code.parse()?;
        parse_select_macro(ts)
    }

    #[test]
    fn test_parse_basic_branches() {
        let parsed = parse(
            r#"
            _ = rx.recv() => {
                handle();
            }
            n = reader.read_exact(&mut buf) => handle_read(n),
            _ = shutdown.cancelled() => break
            "#,
        )
        .expect("should parse basic branches");

        assert!(!parsed.biased);
        assert_eq!(parsed.branches.len(), 3);
        assert!(parsed.else_branch.is_none());
    }

    #[test]
    fn test_parse_biased_and_precondition_guards() {
        let parsed = parse(
            r#"
            biased;
            val = rx.recv(), if enabled && !paused => {
                process(val);
            },
            _ = timer.tick(), if is_active() => tick(),
            "#,
        )
        .expect("should parse biased select with guards");

        assert!(parsed.biased);
        assert_eq!(parsed.branches.len(), 2);
        assert!(parsed.branches[0].guard.is_some());
        assert!(parsed.branches[1].guard.is_some());
    }

    #[test]
    fn test_parse_else_branch() {
        let parsed = parse(
            r#"
            Some(msg) = rx.recv(), if open => handle(msg),
            else => break,
            "#,
        )
        .expect("should parse else branch");

        assert_eq!(parsed.branches.len(), 1);
        assert!(parsed.else_branch.is_some());
    }

    #[test]
    fn test_handler_expr_separated_from_future_expr() {
        let parsed = parse(
            r#"
            _ = rx.recv() => {
                writer.write_all(&buf).await?;
            }
            _ = reader.read_exact(&mut buf) => {
                done();
            }
            "#,
        )
        .expect("should parse");

        assert_eq!(parsed.branches.len(), 2);
        match &parsed.branches[0].future_expr {
            Expr::MethodCall(mc) => assert_eq!(mc.method, "recv"),
            other => panic!("expected recv method call, got {other:?}"),
        }
        match &parsed.branches[1].future_expr {
            Expr::MethodCall(mc) => assert_eq!(mc.method, "read_exact"),
            other => panic!("expected read_exact method call, got {other:?}"),
        }
    }

    #[test]
    fn test_complex_patterns() {
        let parsed = parse(
            r#"
            Ok(n) | Err(n) = foo() => n,
            Some(Ok(msg)) = stream.next() => { use_msg(msg); }
            "#,
        )
        .expect("should parse complex patterns");

        assert_eq!(parsed.branches.len(), 2);
        assert!(matches!(parsed.branches[0].pat, Pat::Or(_)));
    }

    #[test]
    fn test_invalid_tokens_return_err_without_panic() {
        assert!(parse("this is not valid select syntax").is_err());
        assert!(parse("_ = a() => foo() _ = b() => bar()").is_err());
        assert!(parse("else => break, _ = a() => {}").is_err());
    }

    #[test]
    fn test_is_select_macro_path() {
        let p_qual: syn::Path = syn::parse_str("tokio::select").unwrap();
        let p_abs: syn::Path = syn::parse_str("::tokio::select").unwrap();
        let p_bare: syn::Path = syn::parse_str("select").unwrap();
        let p_other: syn::Path = syn::parse_str("futures::select").unwrap();

        assert!(is_select_macro_path(&p_qual, false));
        assert!(is_select_macro_path(&p_abs, false));
        assert!(is_select_macro_path(&p_bare, true));
        assert!(!is_select_macro_path(&p_bare, false));
        assert!(!is_select_macro_path(&p_other, true));
    }
}
