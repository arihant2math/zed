//! Doc comments containing backslashes on items with an attribute macro (typst's `#[ty]`, `#[elem]`,
//! `#[func]`, `#[scope]`): the doc text reaches the proc macro server unescaped, the server rejects the
//! token stream ("unsupported proc macro punctuation character '['" / '\\'), the expansion fails and
//! the item vanishes. Every use of `Length` and `Str` below is "Unresolved reference".

use rover_qa_u3_attr::ty;

/// A length, e.g. `{2.54cm}`:
/// ```example
/// #(3em + 5pt).em \
/// ```
#[ty(cast, name = "length")]
#[derive(Default, Clone, Copy)]
pub struct Length {
    pub abs: f64,
}

impl Length {
    pub fn zero() -> Self {
        Length { abs: 0.0 }
    }
}

/// A string. Escapes: `[\\]` for a backslash, `[\"]` for a quote, `[\n]` for a newline.
#[ty(scope, name = "str")]
#[derive(Default, Clone)]
pub struct Str(String);

pub fn use_them(l: Length, s: &Str) -> f64 {
    l.abs + Length::zero().abs + s.0.len() as f64
}
