//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/CfgOptions.kt

use std::fmt;
use std::ops::Add;

use rustc_hash::{FxHashMap, FxHashSet};

/// The `cfg` options a crate is compiled with: names (`unix`, `debug_assertions`) and key-value
/// pairs (`target_os = "linux"`, `feature = "std"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgOptions {
    pub key_value_options: FxHashMap<String, FxHashSet<String>>,
    pub name_options: FxHashSet<String>,
}

impl CfgOptions {
    pub fn new(
        key_value_options: FxHashMap<String, FxHashSet<String>>,
        name_options: FxHashSet<String>,
    ) -> CfgOptions {
        CfgOptions {
            key_value_options,
            name_options,
        }
    }

    pub fn empty() -> CfgOptions {
        CfgOptions::new(FxHashMap::default(), FxHashSet::default())
    }

    pub fn is_name_enabled(&self, name: &str) -> bool {
        self.name_options.contains(name)
    }

    pub fn is_name_value_enabled(&self, name: &str, value: &str) -> bool {
        self.key_value_options
            .get(name)
            .is_some_and(|values| values.contains(value))
    }

    /// Parses options in the format of `rustc --print cfg` and build script `cargo:rustc-cfg`
    /// directives: `name` or `key="value"`.
    pub fn parse<S: AsRef<str>>(raw_cfg_options: &[S]) -> CfgOptions {
        let mut key_value_options: FxHashMap<String, FxHashSet<String>> = FxHashMap::default();
        let mut name_options = FxHashSet::default();

        for option in raw_cfg_options {
            match option.as_ref().split_once('=') {
                Some((key, value)) => {
                    key_value_options
                        .entry(key.to_owned())
                        .or_default()
                        .insert(value.trim_matches('"').to_owned());
                }
                None => {
                    name_options.insert(option.as_ref().to_owned());
                }
            }
        }

        CfgOptions::new(key_value_options, name_options)
    }
}

/// The options of a typical `x86_64-unknown-linux-gnu` target, used by tests.
impl Default for CfgOptions {
    fn default() -> CfgOptions {
        let key_value_options = [
            (
                "target_has_atomic",
                &["8", "16", "32", "64", "ptr", "cas"][..],
            ),
            ("target_arch", &["x86_64"]),
            ("target_endian", &["little"]),
            ("target_env", &["gnu"]),
            ("target_family", &["unix"]),
            ("target_os", &["linux"]),
            ("target_pointer_width", &["64"]),
            ("feature", &["use_std"]),
        ]
        .into_iter()
        .map(|(key, values)| {
            let values = values.iter().map(|value| value.to_string()).collect();
            (key.to_owned(), values)
        })
        .collect();
        let name_options = ["debug_assertions", "unix"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        CfgOptions::new(key_value_options, name_options)
    }
}

/// Options of `other` take precedence: a key present in both keeps only the values of `other`.
impl Add for CfgOptions {
    type Output = CfgOptions;

    fn add(mut self, other: CfgOptions) -> CfgOptions {
        self.key_value_options.extend(other.key_value_options);
        self.name_options.extend(other.name_options);
        self
    }
}

/// A `cfg` predicate as written in `#[cfg(...)]` attributes, `--cfg` flags and
/// `[target.'cfg(...)'.dependencies]` manifest tables.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CfgPredicate {
    NameOption(String),
    NameValueOption(String, String),
    All(Vec<CfgPredicate>),
    Any(Vec<CfgPredicate>),
    Not(Box<CfgPredicate>),
}

impl CfgPredicate {
    /// Parses either a bare predicate (`unix`, `all(unix, target_os = "linux")`) or a
    /// predicate wrapped in `cfg(...)`. Returns `None` on malformed input.
    pub fn parse(text: &str) -> Option<CfgPredicate> {
        let mut parser = CfgParser { rest: text };
        let predicate = parser.predicate()?;
        let predicate = match predicate {
            ParsedItem::Wrapped(name, mut list) if name == "cfg" && list.len() == 1 => {
                list.pop()?
            }
            ParsedItem::Wrapped(..) => return None,
            ParsedItem::Plain(predicate) => predicate,
        };
        parser.skip_whitespace();
        parser.rest.is_empty().then_some(predicate)
    }

    /// Evaluates the predicate the way rustc does: unknown options are disabled.
    pub fn evaluate(&self, options: &CfgOptions) -> bool {
        match self {
            CfgPredicate::NameOption(name) => options.is_name_enabled(name),
            CfgPredicate::NameValueOption(name, value) => {
                options.is_name_value_enabled(name, value)
            }
            CfgPredicate::All(list) => list.iter().all(|predicate| predicate.evaluate(options)),
            CfgPredicate::Any(list) => list.iter().any(|predicate| predicate.evaluate(options)),
            CfgPredicate::Not(predicate) => !predicate.evaluate(options),
        }
    }
}

impl fmt::Display for CfgPredicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn write_list(
            f: &mut fmt::Formatter<'_>,
            name: &str,
            list: &[CfgPredicate],
        ) -> fmt::Result {
            write!(f, "{name}(")?;
            for (index, predicate) in list.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{predicate}")?;
            }
            f.write_str(")")
        }

        match self {
            CfgPredicate::NameOption(name) => f.write_str(name),
            CfgPredicate::NameValueOption(name, value) => write!(f, "{name} = {value:?}"),
            CfgPredicate::All(list) => write_list(f, "all", list),
            CfgPredicate::Any(list) => write_list(f, "any", list),
            CfgPredicate::Not(predicate) => write!(f, "not({predicate})"),
        }
    }
}

/// A parsed meta item: either a predicate, or a call-like item such as `cfg(...)` whose
/// meaning depends on the context.
enum ParsedItem {
    Plain(CfgPredicate),
    Wrapped(String, Vec<CfgPredicate>),
}

struct CfgParser<'a> {
    rest: &'a str,
}

impl CfgParser<'_> {
    fn skip_whitespace(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, token: char) -> bool {
        self.skip_whitespace();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn identifier(&mut self) -> Option<String> {
        self.skip_whitespace();
        let mut chars = self.rest.char_indices();
        let (_, first) = chars.next()?;
        if !(first == '_' || first.is_alphabetic()) {
            return None;
        }
        let end = chars
            .find(|&(_, char)| !(char == '_' || char.is_alphanumeric()))
            .map_or(self.rest.len(), |(index, _)| index);
        let (identifier, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(identifier.to_owned())
    }

    fn string(&mut self) -> Option<String> {
        self.skip_whitespace();
        let mut chars = self.rest.strip_prefix('"')?.char_indices();
        let mut value = String::new();
        while let Some((index, char)) = chars.next() {
            match char {
                '"' => {
                    self.rest = &self.rest[index + 2..];
                    return Some(value);
                }
                '\\' => match chars.next()?.1 {
                    'n' => value.push('\n'),
                    't' => value.push('\t'),
                    'r' => value.push('\r'),
                    '0' => value.push('\0'),
                    escaped @ ('\\' | '"' | '\'') => value.push(escaped),
                    _ => return None,
                },
                _ => value.push(char),
            }
        }
        None
    }

    fn predicate(&mut self) -> Option<ParsedItem> {
        let name = self.identifier()?;
        if self.eat('=') {
            let value = self.string()?;
            return Some(ParsedItem::Plain(CfgPredicate::NameValueOption(
                name, value,
            )));
        }
        if !self.eat('(') {
            return Some(ParsedItem::Plain(CfgPredicate::NameOption(name)));
        }
        let list = self.predicate_list()?;
        Some(match name.as_str() {
            "all" => ParsedItem::Plain(CfgPredicate::All(list)),
            "any" => ParsedItem::Plain(CfgPredicate::Any(list)),
            "not" => {
                let [single] = <[CfgPredicate; 1]>::try_from(list).ok()?;
                ParsedItem::Plain(CfgPredicate::Not(Box::new(single)))
            }
            _ => ParsedItem::Wrapped(name, list),
        })
    }

    /// Parses a comma-separated list after `(` up to and including the closing `)`.
    fn predicate_list(&mut self) -> Option<Vec<CfgPredicate>> {
        let mut list = Vec::new();
        loop {
            if self.eat(')') {
                return Some(list);
            }
            match self.predicate()? {
                ParsedItem::Plain(predicate) => list.push(predicate),
                ParsedItem::Wrapped(..) => return None,
            }
            if !self.eat(',') {
                return self.eat(')').then_some(list);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_options() {
        let options = CfgOptions::parse(&[
            "unix",
            "target_os=\"linux\"",
            "target_has_atomic=\"8\"",
            "target_has_atomic=\"ptr\"",
            "key=a=b",
        ]);
        assert!(options.is_name_enabled("unix"));
        assert!(!options.is_name_enabled("windows"));
        assert!(options.is_name_value_enabled("target_os", "linux"));
        assert!(options.is_name_value_enabled("target_has_atomic", "8"));
        assert!(options.is_name_value_enabled("target_has_atomic", "ptr"));
        assert!(!options.is_name_value_enabled("target_has_atomic", "16"));
        assert!(options.is_name_value_enabled("key", "a=b"));
        assert!(!options.is_name_enabled("target_os"));
    }

    #[test]
    fn plus_overrides_key_value_options() {
        let options = CfgOptions::parse(&["a", "k=\"1\""]) + CfgOptions::parse(&["b", "k=\"2\""]);
        assert!(options.is_name_enabled("a") && options.is_name_enabled("b"));
        assert!(!options.is_name_value_enabled("k", "1"));
        assert!(options.is_name_value_enabled("k", "2"));
    }

    #[test]
    fn default_options() {
        let options = CfgOptions::default();
        assert!(options.is_name_enabled("unix"));
        assert!(options.is_name_enabled("debug_assertions"));
        assert!(options.is_name_value_enabled("target_os", "linux"));
        assert!(options.is_name_value_enabled("feature", "use_std"));
        assert_eq!(CfgOptions::empty() + options.clone(), options);
    }

    #[test]
    fn parse_predicates() {
        assert_eq!(
            CfgPredicate::parse("cfg(unix)"),
            Some(CfgPredicate::NameOption("unix".into()))
        );
        assert_eq!(
            CfgPredicate::parse(r#" all( unix , target_os = "li\"nux", not(test), ) "#),
            Some(CfgPredicate::All(vec![
                CfgPredicate::NameOption("unix".into()),
                CfgPredicate::NameValueOption("target_os".into(), "li\"nux".into()),
                CfgPredicate::Not(Box::new(CfgPredicate::NameOption("test".into()))),
            ]))
        );
        assert_eq!(
            CfgPredicate::parse("any()"),
            Some(CfgPredicate::Any(vec![]))
        );
        for malformed in [
            "",
            "cfg(unix",
            "not(a, b)",
            "foo(a)",
            "all(cfg(a))",
            "a = b",
            "a = \"b",
            "unix windows",
            "cfg(a, b)",
        ] {
            assert_eq!(CfgPredicate::parse(malformed), None, "{malformed}");
        }
    }

    #[test]
    fn evaluate_predicates() {
        let options = CfgOptions::default();
        let evaluate = |text: &str| CfgPredicate::parse(text).unwrap().evaluate(&options);
        assert!(evaluate("cfg(unix)"));
        assert!(!evaluate("windows"));
        assert!(evaluate(r#"all(unix, target_pointer_width = "64")"#));
        assert!(!evaluate(r#"all(unix, target_os = "macos")"#));
        assert!(evaluate(r#"any(windows, target_os = "linux")"#));
        assert!(!evaluate("any()"));
        assert!(evaluate("all()"));
        assert!(evaluate("not(test)"));
    }

    #[test]
    fn display_predicate() {
        let text = r#"all(unix, any(feature = "a", not(test)))"#;
        assert_eq!(CfgPredicate::parse(text).unwrap().to_string(), text);
    }
}
