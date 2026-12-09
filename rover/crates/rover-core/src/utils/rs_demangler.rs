//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/RsDemangler.kt

use std::iter::Peekable;
use std::sync::LazyLock;

use regex::Regex;

/// Demangles Rust compiler symbol names, a port of the
/// [rustc-demangle](https://crates.io/crates/rustc-demangle) crate.
///
/// [`RsDemangler::demangle`] returns a [`Demangle`] value describing the demangled version of a
/// symbol name. The demangled representation is the same as the original if the name doesn't
/// look like a mangled symbol name.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDemangler;

/// A demangled symbol name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Demangle {
    pub original: String,
    pub inner: String,
    pub suffix: String,
    pub is_valid: bool,
    /// The number of `::`-separated elements in the original name.
    pub elements_num: usize,
}

impl Demangle {
    /// Renders the demangled name, without the trailing hash element if `skip_hash` is set.
    pub fn format(&self, skip_hash: bool) -> String {
        todo!()
    }
}

impl RsDemangler {
    /// Demangles a Rust symbol into a more readable version.
    ///
    /// Rust symbols are lists of `::`-separated identifiers mangled C++-style: the symbol is
    /// prefixed with `_ZN`, each element of the path is emitted as its length followed by the
    /// element, and the path ends with `E`. For example, `_ZN4testE` demangles to `test` and
    /// `_ZN3foo3barE` to `foo::bar`. Symbols that don't look like that are kept as is.
    pub fn demangle(name: &str) -> Demangle {
        todo!()
    }

    /// Like [`RsDemangler::demangle`], but returns `None` if `name` does not look like a Rust
    /// symbol instead of "demangling" it as a no-op.
    pub fn try_demangle(name: &str) -> Option<Demangle> {
        let sym = RsDemangler::demangle(name);
        sym.is_valid.then_some(sym)
    }

    /// Rust hashes are hex digits with an `h` prepended.
    fn is_rust_hash(text: &str) -> bool {
        RUST_HASH_RE.is_match(text)
    }

    fn is_symbol_like(text: &str) -> bool {
        text.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch.is_ascii_punctuation())
    }
}

static RUST_HASH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^h[0-9a-fA-F]*$").expect("invariant: valid regex"));

const DOLLAR_TABLE: &[(&str, &str)] = &[
    ("$SP$", "@"),
    ("$BP$", "*"),
    ("$RF$", "&"),
    ("$LT$", "<"),
    ("$GT$", ">"),
    ("$LP$", "("),
    ("$RP$", ")"),
    ("$C$", ","),
    // In theory we can demangle any Unicode code point, but for simplicity we just catch the
    // common ones.
    ("$u7e$", "~"),
    ("$u20$", " "),
    ("$u27$", "'"),
    ("$u3d$", "="),
    ("$u5b$", "["),
    ("$u5d$", "]"),
    ("$u7b$", "{"),
    ("$u7d$", "}"),
    ("$u3b$", ";"),
    ("$u2b$", "+"),
    ("$u21$", "!"),
    ("$u22$", "\""),
];

/// Takes up to `count` items from `iter`.
fn take<I: Iterator>(iter: &mut I, count: usize) -> Vec<I::Item> {
    iter.take(count).collect()
}

/// Parses the decimal number at the start of `iter`, `0` if there is none and `None` if it
/// overflows.
fn parse_int<I: Iterator<Item = char>>(iter: &mut Peekable<I>) -> Option<usize> {
    todo!()
}
