use proc_macro::{TokenStream, TokenTree};

/// A `#[test]` replacement (like nushell's `nu_test_support::test`) that accepts and removes
/// `#[deps(..)]` helper attributes.
#[proc_macro_attribute]
pub fn test(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut tokens = item.into_iter().peekable();
    let mut kept: Vec<TokenTree> = Vec::new();
    while let Some(TokenTree::Punct(p)) = tokens.peek() {
        if p.as_char() != '#' {
            break;
        }
        let hash = tokens.next().unwrap();
        let group = tokens.next().unwrap();
        if !group.to_string().starts_with("[deps") {
            kept.extend([hash, group]);
        }
    }
    let mut out: TokenStream = "#[::core::prelude::v1::test]".parse().unwrap();
    out.extend(kept);
    out.extend(tokens);
    out
}

/// Replaces `extern "SQL" { fn name<..>(..) -> ..; }` by `pub mod name { pub const NAME: &str = "name"; }`.
#[proc_macro_attribute]
pub fn sql_functions(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut out = String::new();
    for token in item {
        if let TokenTree::Group(body) = token {
            let mut tokens = body.stream().into_iter();
            while let Some(token) = tokens.next() {
                if matches!(&token, TokenTree::Ident(i) if i.to_string() == "fn") {
                    if let Some(name) = tokens.next() {
                        out.push_str(&format!("pub mod {name} {{ pub const NAME: &str = \"{name}\"; }}\n"));
                    }
                }
            }
        }
    }
    out.parse().unwrap()
}
