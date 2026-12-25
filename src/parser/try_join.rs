use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Token};

#[derive(Debug, Clone)]
pub struct TryJoinMacro {
    pub futures: Vec<Expr>,
}

pub fn parse_try_join_macro(tokens: TokenStream) -> syn::Result<TryJoinMacro> {
    syn::parse2(tokens)
}

pub fn is_try_join_macro_path(path: &syn::Path, imported_try_join: bool) -> bool {
    let len = path.segments.len();
    if len == 0 {
        return false;
    }
    if path.segments[len - 1].ident != "try_join" {
        return false;
    }
    if len == 1 {
        return imported_try_join;
    }
    let prev = &path.segments[len - 2].ident;
    prev == "tokio" || prev == "futures" || prev == "futures_util"
}

impl Parse for TryJoinMacro {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let parsed = Punctuated::<Expr, Token![,]>::parse_terminated(input)?;
        Ok(TryJoinMacro {
            futures: parsed.into_iter().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_try_join_multiple_futures() {
        let ts: TokenStream = "reader.read_exact(&mut a), writer.write_all(&b),"
            .parse()
            .unwrap();
        let parsed = parse_try_join_macro(ts).unwrap();
        assert_eq!(parsed.futures.len(), 2);
    }

    #[test]
    fn test_parse_try_join_empty_and_single() {
        let empty = parse_try_join_macro("".parse().unwrap()).unwrap();
        assert!(empty.futures.is_empty());

        let single = parse_try_join_macro("foo()".parse().unwrap()).unwrap();
        assert_eq!(single.futures.len(), 1);
    }

    #[test]
    fn test_is_try_join_macro_path() {
        let tokio_tj: syn::Path = syn::parse_str("tokio::try_join").unwrap();
        let abs_tokio: syn::Path = syn::parse_str("::tokio::try_join").unwrap();
        let futures_tj: syn::Path = syn::parse_str("futures::try_join").unwrap();
        let bare: syn::Path = syn::parse_str("try_join").unwrap();
        let other: syn::Path = syn::parse_str("my_mod::try_join").unwrap();

        assert!(is_try_join_macro_path(&tokio_tj, false));
        assert!(is_try_join_macro_path(&abs_tokio, false));
        assert!(is_try_join_macro_path(&futures_tj, false));
        assert!(is_try_join_macro_path(&bare, true));
        assert!(!is_try_join_macro_path(&bare, false));
        assert!(!is_try_join_macro_path(&other, true));
    }
}
