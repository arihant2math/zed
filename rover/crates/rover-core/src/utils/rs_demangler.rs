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
        if !self.is_valid {
            return self.original.clone();
        }

        let mut out = String::new();
        let mut inner = self.inner.clone();
        for element_idx in 0..self.elements_num {
            let mut iter = inner.chars().peekable();
            let len = parse_int(&mut iter).unwrap_or(0);
            let mut rest: String = take(&mut iter, len).into_iter().collect();
            inner = iter.collect();

            if skip_hash && element_idx + 1 == self.elements_num && RsDemangler::is_rust_hash(&rest)
            {
                break;
            }

            if element_idx != 0 {
                out.push_str("::");
            }

            if rest.starts_with("_$") {
                rest.remove(0);
            }

            while !rest.is_empty() {
                if rest.starts_with('.') {
                    out.push_str("::");
                    let skip: usize = rest.chars().take(2).map(char::len_utf8).sum();
                    rest.drain(..skip);
                } else if rest.starts_with('$') {
                    match DOLLAR_TABLE.iter().find(|(pat, _)| rest.starts_with(pat)) {
                        Some((pat, demangled)) => {
                            out.push_str(demangled);
                            rest.drain(..pat.len());
                        }
                        None => {
                            out.push_str(&rest);
                            break;
                        }
                    }
                } else {
                    let idx = rest.find(['$', '.']).unwrap_or(rest.len());
                    out.push_str(&rest[..idx]);
                    rest.drain(..idx);
                }
            }
        }

        out.push_str(&self.suffix);
        out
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
        let mut text = name;

        // During ThinLTO LLVM may import and rename internal symbols, so strip out those endings
        // first as they're one of the last manglings applied to symbol names.
        const LLVM: &str = ".llvm.";
        if let Some(llvm_index) = text.find(LLVM) {
            let candidate = &text[llvm_index + LLVM.len()..];
            let all_hex = candidate
                .chars()
                .all(|ch| matches!(ch, 'A'..='F' | '0'..='9' | '@'));
            if all_hex {
                text = &text[..llvm_index];
            }
        }

        // Output like LLVM IR adds extra period-delimited words. See if we are in that case and
        // save the trailing words if so.
        let mut suffix = "";
        if let Some(e_index) = text.rfind("E.") {
            // Split at the point after the E, before the period.
            let (head, tail) = text.split_at(e_index + 1);
            if RsDemangler::is_symbol_like(tail) {
                text = head;
                suffix = tail;
            }
        }

        // First validate the symbol. If it doesn't look like anything we're expecting, we just
        // print it literally. Note that we must handle non-Rust symbols because we could have any
        // function in the backtrace.
        let len = text.chars().count();
        let mut is_valid = true;
        let mut inner = "";
        if len > 4 && text.starts_with("_ZN") && text.ends_with('E') {
            inner = &text[3..text.len() - 1];
        } else if len > 3 && text.starts_with("ZN") && text.ends_with('E') {
            // On Windows, dbghelp strips leading underscores, so we accept "ZN...E" form too.
            inner = &text[2..text.len() - 1];
        } else if len > 5 && text.starts_with("__ZN") && text.ends_with('E') {
            // On OSX, symbols are prefixed with an extra _.
            inner = &text[4..text.len() - 1];
        } else {
            is_valid = false;
        }

        // Only work with ASCII text.
        if !inner.is_ascii() {
            is_valid = false;
        }

        let mut elements_num = 0;
        if is_valid {
            let mut chars = inner.chars().peekable();
            while is_valid {
                match parse_int(&mut chars) {
                    None => is_valid = false,
                    Some(0) => {
                        is_valid = chars.peek().is_none();
                        break;
                    }
                    Some(count) => {
                        if take(&mut chars, count).len() != count {
                            is_valid = false;
                        } else {
                            elements_num += 1;
                        }
                    }
                }
            }
        }

        Demangle {
            original: text.to_owned(),
            inner: inner.to_owned(),
            suffix: suffix.to_owned(),
            is_valid,
            elements_num,
        }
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
    let mut number: usize = 0;
    while let Some(digit) = iter.peek().and_then(|ch| ch.to_digit(10)) {
        iter.next();
        number = number.checked_mul(10)?.checked_add(digit as usize)?;
    }
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demangles_paths() {
        let sym = RsDemangler::demangle("_ZN3foo3barE");
        assert_eq!(sym.format(false), "foo::bar");
        let sym =
            RsDemangler::demangle("_ZN4core3fmt9Arguments6new_v117h0123456789abcdefE.llvm.1A@2");
        assert_eq!(sym.format(true), "core::fmt::Arguments::new_v1");
        assert!(RsDemangler::try_demangle("main").is_none());
        assert_eq!(
            RsDemangler::demangle("_ZN5a$LT$bE").format(false),
            "_ZN5a$LT$bE"
        );
    }
}
