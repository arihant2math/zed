//! A reader of the Kotlin builder DSLs test methods pass as lambdas, like
//! `fileTree { dir("src") { rust("main.rs", """...""") } }`: a block of call chains whose
//! arguments are string literals (with `trimIndent`/`trimMargin`), nested lambdas or other
//! expressions kept as text.

use crate::file_tree::{FileTree, FileTreeBuilder, file_tree};
use crate::json_runner::{Arg, Call, Unsupported};
use crate::util::{trim_indent, trim_margin};

/// An argument of a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KtValue {
    /// A string literal without templates, after `trimIndent()`/`trimMargin()`.
    String(String),
    /// A lambda `{ ... }` consisting of call chains.
    Lambda(Vec<KtChain>),
    /// Any other expression, as written.
    Other(String),
}

impl KtValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            KtValue::String(value) => Some(value),
            _ => None,
        }
    }
}

/// A call `name<T>(args) { lambda }`; the trailing lambda is the last argument. A receiver
/// property like `myFixture` in `myFixture.type("x")` is a call without arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KtCall {
    pub name: String,
    pub type_args: Vec<String>,
    pub args: Vec<(Option<String>, KtValue)>,
}

impl KtCall {
    pub fn positional(&self) -> impl Iterator<Item = &KtValue> {
        self.args
            .iter()
            .filter(|(name, _)| name.is_none())
            .map(|(_, value)| value)
    }

    pub fn named(&self, name: &str) -> Option<&KtValue> {
        self.args
            .iter()
            .find(|(arg_name, _)| arg_name.as_deref() == Some(name))
            .map(|(_, value)| value)
    }

    /// The `index`-th positional string argument.
    pub fn string(&self, index: usize) -> Result<&str, Unsupported> {
        self.positional()
            .nth(index)
            .and_then(KtValue::as_str)
            .ok_or_else(|| {
                Unsupported::new(format!("`{}` needs a string argument #{index}", self.name))
            })
    }

    /// The trailing lambda.
    pub fn lambda(&self) -> Option<&[KtChain]> {
        match self.args.last() {
            Some((None, KtValue::Lambda(body))) => Some(body),
            _ => None,
        }
    }
}

impl KtCall {
    /// The call as the corpus extractor would have recorded it, for the drivers of literal
    /// calls; lambdas are not literal.
    pub fn to_call(&self) -> Result<Call, Unsupported> {
        let args = self
            .args
            .iter()
            .map(|(name, value)| {
                let value = value.to_arg()?;
                Ok(match name {
                    Some(name) => Arg::Named {
                        name: name.clone(),
                        value: Box::new(value),
                    },
                    None => value,
                })
            })
            .collect::<Result<_, Unsupported>>()?;
        Ok(Call {
            callee: self.name.clone(),
            args,
            defined_in: None,
            type_args: self.type_args.clone(),
        })
    }
}

impl KtValue {
    fn to_arg(&self) -> Result<Arg, Unsupported> {
        match self {
            KtValue::String(value) => Ok(Arg::String {
                value: value.clone(),
            }),
            KtValue::Lambda(_) => Err(Unsupported::new("a lambda argument is not literal")),
            KtValue::Other(text) => Ok(other_to_arg(text)),
        }
    }
}

/// A literal, a symbol like `Foo::class` or `Enum.VARIANT`, or a call like
/// `listOf("a", "b")`; anything else stays code.
fn other_to_arg(text: &str) -> Arg {
    if let Ok(value) = text.parse::<serde_json::Value>()
        && (value.is_boolean() || value.is_number() || value.is_null())
    {
        return Arg::Literal { value };
    }
    let mut chars = text.chars();
    if let (Some('\''), Some(c), Some('\''), None) =
        (chars.next(), chars.next(), chars.next(), chars.next())
    {
        return Arg::Char {
            value: c.to_string(),
        };
    }
    let is_symbol = text
        .strip_suffix("::class")
        .unwrap_or(text)
        .split('.')
        .all(|segment| {
            segment
                .chars()
                .next()
                .is_some_and(|it| it.is_alphabetic() || it == '_')
                && segment.chars().all(|it| it.is_alphanumeric() || it == '_')
        });
    if is_symbol {
        return Arg::Symbol {
            name: text.to_owned(),
        };
    }
    if let Ok(body) = parse_lambda(text)
        && let [chain] = body.as_slice()
        && let [call] = chain.as_slice()
        && let Ok(Call { callee, args, .. }) = call.to_call()
    {
        return Arg::Call { callee, args };
    }
    Arg::Code {
        text: text.to_owned(),
    }
}

/// A statement `a(...).b(...)`, receiver first.
pub type KtChain = Vec<KtCall>;

/// Parses a lambda `{ ... }` (or a bare block of statements) into its call chains.
pub fn parse_lambda(code: &str) -> Result<Vec<KtChain>, Unsupported> {
    let mut parser = Parser { text: code, pos: 0 };
    parser.skip_trivia();
    let body = if parser.eat("{") {
        let body = parser.block()?;
        parser.expect("}")?;
        body
    } else {
        parser.block()?
    };
    parser.skip_trivia();
    if parser.pos != code.len() {
        return Err(parser.error("unexpected text"));
    }
    Ok(body)
}

/// The tree of a `FileTreeBuilder` lambda `{ ... }` or of a `fileTree { ... }` expression.
pub fn file_tree_from_kotlin(code: &str) -> Result<FileTree, Unsupported> {
    let mut body = parse_lambda(code)?;
    if let [chain] = body.as_slice()
        && let [call] = chain.as_slice()
        && call.name == "fileTree"
        && let Some(lambda) = call.lambda()
    {
        body = lambda.to_vec();
    }
    let mut result = Ok(());
    let tree = file_tree(|builder| result = build_file_tree(builder, &body));
    result.map(|()| tree)
}

fn build_file_tree(builder: &mut FileTreeBuilder, body: &[KtChain]) -> Result<(), Unsupported> {
    for chain in body {
        let [call] = chain.as_slice() else {
            return Err(Unsupported::new(format!(
                "unsupported file tree statement {chain:?}"
            )));
        };
        match call.name.as_str() {
            "dir" => {
                let name = call.string(0)?;
                let lambda = call
                    .lambda()
                    .ok_or_else(|| Unsupported::new("`dir` without a lambda"))?;
                let mut result = Ok(());
                builder.dir(name, |builder| result = build_file_tree(builder, lambda));
                result?;
            }
            "rust" | "toml" | "file" => {
                builder.file(call.string(0)?, Some(call.string(1)?));
            }
            "symlink" => {
                builder.symlink(call.string(0)?, call.string(1)?);
            }
            other => {
                return Err(Unsupported::new(format!(
                    "unsupported file tree builder call `{other}`"
                )));
            }
        }
    }
    Ok(())
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn error(&self, message: &str) -> Unsupported {
        let context: String = self.rest().chars().take(40).collect();
        Unsupported::new(format!("cannot read Kotlin DSL: {message} at `{context}`"))
    }

    fn skip_trivia(&mut self) {
        loop {
            let rest = self.rest();
            let trimmed = rest.trim_start();
            self.pos += rest.len() - trimmed.len();
            if trimmed.starts_with("//") {
                self.pos += trimmed.find('\n').unwrap_or(trimmed.len());
            } else if trimmed.starts_with("/*") {
                self.pos += trimmed.find("*/").map_or(trimmed.len(), |it| it + 2);
            } else {
                return;
            }
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip_trivia();
        if self.rest().starts_with(token) {
            self.pos += token.len();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, token: &str) -> Result<(), Unsupported> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(self.error(&format!("expected `{token}`")))
        }
    }

    fn at(&mut self, token: &str) -> bool {
        self.skip_trivia();
        self.rest().starts_with(token)
    }

    fn ident(&mut self) -> Option<String> {
        self.skip_trivia();
        let rest = self.rest();
        let len = rest
            .char_indices()
            .find(|&(index, c)| {
                !(c == '_' || c.is_alphanumeric()) || (index == 0 && c.is_numeric())
            })
            .map_or(rest.len(), |(index, _)| index);
        if len == 0 {
            return None;
        }
        let ident = rest[..len].to_owned();
        self.pos += len;
        Some(ident)
    }

    /// Statements up to a `}` or the end.
    fn block(&mut self) -> Result<Vec<KtChain>, Unsupported> {
        let mut statements = Vec::new();
        loop {
            while self.eat(";") {}
            if self.at("}") || self.rest().is_empty() {
                return Ok(statements);
            }
            statements.push(self.chain()?);
        }
    }

    fn chain(&mut self) -> Result<KtChain, Unsupported> {
        let mut chain = vec![self.call()?];
        while self.eat(".") {
            chain.push(self.call()?);
        }
        Ok(chain)
    }

    fn call(&mut self) -> Result<KtCall, Unsupported> {
        let name = self.ident().ok_or_else(|| self.error("expected a call"))?;
        let mut type_args = Vec::new();
        if self.rest().starts_with('<') {
            self.pos += 1;
            let end = self
                .rest()
                .find('>')
                .ok_or_else(|| self.error("unclosed type arguments"))?;
            type_args = self.rest()[..end]
                .split(',')
                .map(|it| it.trim().to_owned())
                .collect();
            self.pos += end + 1;
        }
        let mut args = Vec::new();
        let mut has_parens = false;
        if self.eat("(") {
            has_parens = true;
            if !self.eat(")") {
                loop {
                    args.push(self.arg()?);
                    if self.eat(")") {
                        break;
                    }
                    self.expect(",")?;
                    if self.eat(")") {
                        break;
                    }
                }
            }
        }
        if self.eat("{") {
            let body = self.block()?;
            self.expect("}")?;
            args.push((None, KtValue::Lambda(body)));
        } else if !has_parens && !self.at(".") {
            return Err(self.error(&format!("`{name}` is not a call")));
        }
        Ok(KtCall {
            name,
            type_args,
            args,
        })
    }

    fn arg(&mut self) -> Result<(Option<String>, KtValue), Unsupported> {
        let start = self.pos;
        if let Some(name) = self.ident()
            && self.eat("=")
            && !self.rest().starts_with('=')
        {
            return Ok((Some(name), self.value()?));
        }
        self.pos = start;
        Ok((None, self.value()?))
    }

    fn value(&mut self) -> Result<KtValue, Unsupported> {
        self.skip_trivia();
        if self.rest().starts_with('"') {
            let start = self.pos;
            let value = self.string()?;
            if self.at(",") || self.at(")") {
                return Ok(KtValue::String(value));
            }
            if self.eat(".trimIndent()") {
                return Ok(KtValue::String(trim_indent(&value)));
            }
            if self.eat(".trimMargin()") {
                return Ok(KtValue::String(trim_margin(&value)));
            }
            self.pos = start;
        } else if self.eat("{") {
            let body = self.block()?;
            self.expect("}")?;
            return Ok(KtValue::Lambda(body));
        }
        self.other()
    }

    /// An expression up to the `,` or `)` ending the argument.
    fn other(&mut self) -> Result<KtValue, Unsupported> {
        let start = self.pos;
        let mut depth = 0usize;
        loop {
            self.skip_trivia();
            let Some(c) = self.rest().chars().next() else {
                return Err(self.error("unterminated argument"));
            };
            match c {
                '"' => {
                    self.string_text()?;
                    continue;
                }
                '(' | '{' | '[' => depth += 1,
                ')' | '}' | ']' if depth == 0 => break,
                ')' | '}' | ']' => depth -= 1,
                ',' if depth == 0 => break,
                _ => {}
            }
            self.pos += c.len_utf8();
        }
        Ok(KtValue::Other(self.text[start..self.pos].trim().to_owned()))
    }

    /// Skips a string literal, templates included.
    fn string_text(&mut self) -> Result<(), Unsupported> {
        let raw = self.rest().starts_with("\"\"\"");
        let quote = if raw { "\"\"\"" } else { "\"" };
        self.pos += quote.len();
        let mut depth = 0usize;
        loop {
            let rest = self.rest();
            let Some(c) = rest.chars().next() else {
                return Err(self.error("unterminated string"));
            };
            if depth == 0 && rest.starts_with(quote) {
                self.pos += quote.len();
                while raw && self.rest().starts_with('"') {
                    self.pos += 1;
                }
                return Ok(());
            }
            match c {
                '\\' if !raw => self.pos += 1,
                '$' if rest[1..].starts_with('{') => {
                    depth += 1;
                    self.pos += 1;
                }
                '}' if depth > 0 => depth -= 1,
                _ => {}
            }
            self.pos += self.rest().chars().next().map_or(0, char::len_utf8);
        }
    }

    /// A string literal without templates.
    fn string(&mut self) -> Result<String, Unsupported> {
        if self.rest().starts_with("\"\"\"") {
            self.pos += 3;
            let end = self
                .rest()
                .find("\"\"\"")
                .ok_or_else(|| self.error("unterminated raw string"))?;
            let mut end = end;
            while self.rest()[end + 3..].starts_with('"') {
                end += 1;
            }
            let value = self.rest()[..end].to_owned();
            self.pos += end + 3;
            if has_template(&value) {
                return Err(self.error("string templates are not supported"));
            }
            return Ok(value.replace("${'$'}", "$"));
        }
        self.pos += 1;
        let mut value = String::new();
        loop {
            let mut chars = self.rest().chars();
            let Some(c) = chars.next() else {
                return Err(self.error("unterminated string"));
            };
            self.pos += c.len_utf8();
            match c {
                '"' => return Ok(value),
                '$' if chars
                    .next()
                    .is_some_and(|it| it == '{' || it == '_' || it.is_alphabetic()) =>
                {
                    return Err(self.error("string templates are not supported"));
                }
                '\\' => {
                    let escaped = chars
                        .next()
                        .ok_or_else(|| self.error("unterminated escape"))?;
                    self.pos += escaped.len_utf8();
                    match escaped {
                        'n' => value.push('\n'),
                        't' => value.push('\t'),
                        'r' => value.push('\r'),
                        'b' => value.push('\u{8}'),
                        '0' => value.push('\0'),
                        'u' => {
                            let hex = self.rest().get(..4).unwrap_or_default();
                            let decoded = u32::from_str_radix(hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .ok_or_else(|| self.error("bad unicode escape"))?;
                            value.push(decoded);
                            self.pos += 4;
                        }
                        other => value.push(other),
                    }
                }
                c => value.push(c),
            }
        }
    }
}

/// Whether a raw string has a template `$name` or `${...}` other than `${'$'}`.
fn has_template(text: &str) -> bool {
    text.match_indices('$').any(|(index, _)| {
        let rest = &text[index + 1..];
        if rest.starts_with("{'$'}") {
            return false;
        }
        rest.chars()
            .next()
            .is_some_and(|it| it == '{' || it == '_' || it.is_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_tree_lambdas() {
        let tree = file_tree_from_kotlin(
            r#"{
                toml("Cargo.toml", """
                    [features]
                    foo = []
                """)
                // a comment
                dir("src") {
                    rust("main.rs", "fn main() {}\n")
                }
            }"#,
        )
        .unwrap();
        assert_eq!(
            tree.files(),
            [
                ("Cargo.toml".to_owned(), Some("[features]\nfoo = []")),
                ("src/main.rs".to_owned(), Some("fn main() {}")),
            ]
        );
    }

    #[test]
    fn file_tree_expressions() {
        let tree = file_tree_from_kotlin(
            r#"fileTree {
                dir("foo") { rust("mod.rs", "fn hello() {}") }
            }"#,
        )
        .unwrap();
        assert_eq!(
            tree.files(),
            [("foo/mod.rs".to_owned(), Some("fn hello() {}"))]
        );
    }

    #[test]
    fn calls_with_named_and_other_arguments() {
        let body = parse_lambda(
            r#"lib("foo", "src/lib.rs", """
                mod foo { fn quux() { /*caret*/ } }
            """.trimIndent()).open(); checkOnTopLevel<RsMod>(); x(a.b(1, 2), flag = true)"#,
        )
        .unwrap();
        assert_eq!(body.len(), 3);
        assert_eq!(body[0][0].name, "lib");
        assert_eq!(
            body[0][0].string(2).unwrap(),
            "mod foo { fn quux() { /*caret*/ } }"
        );
        assert_eq!(body[0][1].name, "open");
        assert_eq!(body[1][0].type_args, ["RsMod"]);
        assert_eq!(
            body[2][0].args,
            [
                (None, KtValue::Other("a.b(1, 2)".to_owned())),
                (Some("flag".to_owned()), KtValue::Other("true".to_owned())),
            ]
        );
    }

    #[test]
    fn calls_convert_to_literal_calls() {
        let body = parse_lambda(
            r#"checkFixByText("Fix", "a", listOf("x", "y"), Foo::class, checkWarn = false, 'c', 1)"#,
        )
        .unwrap();
        let call = body[0][0].to_call().unwrap();
        assert_eq!(call.callee, "checkFixByText");
        assert_eq!(call.string(0).unwrap(), "Fix");
        assert_eq!(call.positional()[2].as_strings().unwrap(), ["x", "y"]);
        assert_eq!(call.positional()[3].symbol_name(), Some("Foo"));
        assert_eq!(call.named_bool("checkWarn"), Some(false));
        assert_eq!(call.positional()[4].as_char(), Some('c'));
        assert!(matches!(call.positional()[5], Arg::Literal { .. }));
    }

    #[test]
    fn templates_are_unsupported() {
        assert!(parse_lambda(r#"rust("main.rs", "fn $name() {}")"#).is_err());
        assert!(parse_lambda(r#"rust("main.rs", """fn ${name}() {}""")"#).is_err());
        assert_eq!(
            parse_lambda(r#"rust("main.rs", """macro_rules! m { (${'$'}x:expr) => {} }""")"#)
                .unwrap()[0][0]
                .string(1)
                .unwrap(),
            "macro_rules! m { ($x:expr) => {} }"
        );
    }
}
