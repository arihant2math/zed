//! Parser for the Grammar-Kit BNF format.

use std::fmt;

use anyhow::{Result, anyhow, bail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// A sequence; empty for `()` and empty rule bodies.
    Sequence(Vec<Expr>),
    Choice(Vec<Expr>),
    /// `x?` or `[x]`.
    Optional(Box<Expr>),
    ZeroOrMore(Box<Expr>),
    OneOrMore(Box<Expr>),
    /// `&x`
    And(Box<Expr>),
    /// `!x`
    Not(Box<Expr>),
    /// A rule or token reference.
    Reference(String),
    /// A string literal; `text` excludes the quotes.
    Literal {
        text: String,
        double_quoted: bool,
    },
    /// `<<name args...>>`, either an external method or a meta rule call.
    External {
        name: String,
        args: Vec<Expr>,
    },
}

impl Expr {
    pub fn children(&self) -> &[Expr] {
        match self {
            Expr::Sequence(children) | Expr::Choice(children) => children,
            Expr::Optional(child)
            | Expr::ZeroOrMore(child)
            | Expr::OneOrMore(child)
            | Expr::And(child)
            | Expr::Not(child) => std::slice::from_ref(child),
            Expr::Reference(_) | Expr::Literal { .. } | Expr::External { .. } => &[],
        }
    }

    pub fn walk(&self, visit: &mut dyn FnMut(&Expr)) {
        visit(self);
        for child in self.children() {
            child.walk(visit);
        }
        if let Expr::External { args, .. } = self {
            for arg in args {
                arg.walk(visit);
            }
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn grouped(f: &mut fmt::Formatter<'_>, expr: &Expr) -> fmt::Result {
            match expr {
                Expr::Sequence(children) if children.len() > 1 => write!(f, "({expr})"),
                Expr::Choice(_) => write!(f, "({expr})"),
                _ => write!(f, "{expr}"),
            }
        }
        match self {
            Expr::Sequence(children) if children.is_empty() => f.write_str("()"),
            Expr::Sequence(children) => {
                for (index, child) in children.iter().enumerate() {
                    if index > 0 {
                        f.write_str(" ")?;
                    }
                    match child {
                        Expr::Sequence(items) if !items.is_empty() => write!(f, "({child})")?,
                        Expr::Choice(_) => write!(f, "({child})")?,
                        _ => write!(f, "{child}")?,
                    }
                }
                Ok(())
            }
            Expr::Choice(children) => {
                for (index, child) in children.iter().enumerate() {
                    if index > 0 {
                        f.write_str(" | ")?;
                    }
                    match child {
                        Expr::Choice(_) => write!(f, "({child})")?,
                        _ => write!(f, "{child}")?,
                    }
                }
                Ok(())
            }
            Expr::Optional(child) => {
                grouped(f, child)?;
                f.write_str("?")
            }
            Expr::ZeroOrMore(child) => {
                grouped(f, child)?;
                f.write_str("*")
            }
            Expr::OneOrMore(child) => {
                grouped(f, child)?;
                f.write_str("+")
            }
            Expr::And(child) => {
                f.write_str("&")?;
                grouped(f, child)
            }
            Expr::Not(child) => {
                f.write_str("!")?;
                grouped(f, child)
            }
            Expr::Reference(name) => f.write_str(name),
            Expr::Literal {
                text,
                double_quoted,
            } => {
                let quote = if *double_quoted { '"' } else { '\'' };
                write!(f, "{quote}{text}{quote}")
            }
            Expr::External { name, args } => {
                write!(f, "<<{name}")?;
                for arg in args {
                    f.write_str(" ")?;
                    grouped(f, arg)?;
                }
                f.write_str(">>")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrValue {
    String { text: String, double_quoted: bool },
    Identifier(String),
    Number(i64),
    Bool(bool),
    List(Vec<ListEntry>),
}

impl AttrValue {
    /// The value as plain text: unquoted strings and identifiers.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            AttrValue::String { text, .. } | AttrValue::Identifier(text) => Some(text),
            _ => None,
        }
    }

    /// The textual items of a string or a list of strings.
    pub fn as_text_list(&self) -> Vec<&str> {
        match self {
            AttrValue::List(entries) => entries
                .iter()
                .filter_map(|entry| entry.value.as_text())
                .collect(),
            value => value.as_text().into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    pub name: Option<String>,
    pub value: AttrValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub name: String,
    /// The pattern of `name("pattern") = value`.
    pub pattern: Option<String>,
    pub value: AttrValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    Private,
    External,
    Meta,
    Left,
    Inner,
    Fake,
    Upper,
}

impl Modifier {
    fn from_name(name: &str) -> Option<Modifier> {
        Some(match name {
            "private" => Modifier::Private,
            "external" => Modifier::External,
            "meta" => Modifier::Meta,
            "left" => Modifier::Left,
            "inner" => Modifier::Inner,
            "fake" => Modifier::Fake,
            "upper" => Modifier::Upper,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub modifiers: Vec<Modifier>,
    pub expr: Expr,
    pub attrs: Vec<Attr>,
    pub line: usize,
}

impl Rule {
    pub fn has(&self, modifier: Modifier) -> bool {
        self.modifiers.contains(&modifier)
    }

    pub fn attr(&self, name: &str) -> Option<&AttrValue> {
        self.attrs
            .iter()
            .find(|attr| attr.name == name && attr.pattern.is_none())
            .map(|attr| &attr.value)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BnfFile {
    pub attrs: Vec<Attr>,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Identifier(String),
    String {
        text: String,
        double_quoted: bool,
    },
    Number(i64),
    /// `::=`
    Defines,
    /// `<<`
    ExternalStart,
    /// `>>`
    ExternalEnd,
    Punct(char),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Identifier(name) => write!(f, "identifier `{name}`"),
            Token::String { text, .. } => write!(f, "string {text:?}"),
            Token::Number(number) => write!(f, "number {number}"),
            Token::Defines => f.write_str("`::=`"),
            Token::ExternalStart => f.write_str("`<<`"),
            Token::ExternalEnd => f.write_str("`>>`"),
            Token::Punct(char) => write!(f, "`{char}`"),
        }
    }
}

fn tokenize(text: &str) -> Result<Vec<(Token, usize)>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut position = 0;
    let mut line = 1;
    while let Some(&char) = chars.get(position) {
        let next = chars.get(position + 1).copied();
        match char {
            '\n' => {
                line += 1;
                position += 1;
            }
            char if char.is_whitespace() => position += 1,
            '/' if next == Some('/') => {
                while chars.get(position).is_some_and(|&char| char != '\n') {
                    position += 1;
                }
            }
            '/' if next == Some('*') => {
                let start_line = line;
                position += 2;
                loop {
                    match chars.get(position) {
                        Some('*') if chars.get(position + 1) == Some(&'/') => {
                            position += 2;
                            break;
                        }
                        Some(&char) => {
                            if char == '\n' {
                                line += 1;
                            }
                            position += 1;
                        }
                        None => bail!("line {start_line}: unterminated block comment"),
                    }
                }
            }
            '\'' | '"' => {
                let start_line = line;
                let mut text = String::new();
                position += 1;
                loop {
                    match chars.get(position) {
                        Some(&quote) if quote == char => {
                            position += 1;
                            break;
                        }
                        Some('\\') => {
                            if let Some(&escaped) = chars.get(position + 1) {
                                text.push('\\');
                                text.push(escaped);
                            }
                            position += 2;
                        }
                        Some('\n') | None => bail!("line {start_line}: unterminated string"),
                        Some(&char) => {
                            text.push(char);
                            position += 1;
                        }
                    }
                }
                tokens.push((
                    Token::String {
                        text,
                        double_quoted: char == '"',
                    },
                    start_line,
                ));
            }
            ':' if next == Some(':') && chars.get(position + 2) == Some(&'=') => {
                tokens.push((Token::Defines, line));
                position += 3;
            }
            '<' if next == Some('<') => {
                tokens.push((Token::ExternalStart, line));
                position += 2;
            }
            '>' if next == Some('>') => {
                tokens.push((Token::ExternalEnd, line));
                position += 2;
            }
            char if char.is_ascii_digit() => {
                let start = position;
                while chars
                    .get(position)
                    .is_some_and(|char| char.is_ascii_digit())
                {
                    position += 1;
                }
                let digits: String = chars[start..position].iter().collect();
                tokens.push((Token::Number(digits.parse()?), line));
            }
            char if char.is_alphabetic() || char == '_' => {
                let start = position;
                while chars
                    .get(position)
                    .is_some_and(|&char| char.is_alphanumeric() || char == '_')
                {
                    position += 1;
                }
                tokens.push((
                    Token::Identifier(chars[start..position].iter().collect()),
                    line,
                ));
            }
            '|' | '(' | ')' | '[' | ']' | '{' | '}' | '?' | '*' | '+' | '&' | '!' | '=' | ','
            | ';' => {
                tokens.push((Token::Punct(char), line));
                position += 1;
            }
            char => bail!("line {line}: unexpected character {char:?}"),
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<(Token, usize)>,
    position: usize,
}

pub fn parse(text: &str) -> Result<BnfFile> {
    let mut parser = Parser {
        tokens: tokenize(text)?,
        position: 0,
    };
    parser.file()
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position).map(|(token, _)| token)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens
            .get(self.position + offset)
            .map(|(token, _)| token)
    }

    fn line(&self) -> usize {
        self.tokens
            .get(self.position)
            .or(self.tokens.last())
            .map_or(1, |&(_, line)| line)
    }

    fn error(&self, expected: &str) -> anyhow::Error {
        match self.peek() {
            Some(token) => anyhow!("line {}: expected {expected}, got {token}", self.line()),
            None => anyhow!("expected {expected}, got end of file"),
        }
    }

    fn eat_punct(&mut self, char: char) -> bool {
        if self.peek() == Some(&Token::Punct(char)) {
            self.position += 1;
            return true;
        }
        false
    }

    fn expect_punct(&mut self, char: char) -> Result<()> {
        if self.eat_punct(char) {
            Ok(())
        } else {
            Err(self.error(&format!("`{char}`")))
        }
    }

    fn identifier(&mut self) -> Result<String> {
        match self.peek() {
            Some(Token::Identifier(name)) => {
                let name = name.clone();
                self.position += 1;
                Ok(name)
            }
            _ => Err(self.error("an identifier")),
        }
    }

    fn file(&mut self) -> Result<BnfFile> {
        let mut file = BnfFile::default();
        while let Some(token) = self.peek() {
            if *token == Token::Punct('{') {
                file.attrs.extend(self.attrs()?);
            } else if self.eat_punct(';') {
            } else {
                file.rules.push(self.rule()?);
            }
        }
        Ok(file)
    }

    /// Whether a new rule (`modifier* name ::=`) starts at the current position.
    fn at_rule_start(&self) -> bool {
        let mut offset = 0;
        while let Some(Token::Identifier(name)) = self.peek_at(offset) {
            if self.peek_at(offset + 1) == Some(&Token::Defines) {
                return true;
            }
            if Modifier::from_name(name).is_none() {
                return false;
            }
            offset += 1;
        }
        false
    }

    fn rule(&mut self) -> Result<Rule> {
        let line = self.line();
        let mut modifiers = Vec::new();
        while let (Some(Token::Identifier(name)), Some(Token::Identifier(_))) =
            (self.peek(), self.peek_at(1))
        {
            let Some(modifier) = Modifier::from_name(name) else {
                return Err(self.error("a rule modifier"));
            };
            modifiers.push(modifier);
            self.position += 1;
        }
        let name = self.identifier()?;
        if self.peek() != Some(&Token::Defines) {
            return Err(self.error("`::=`"));
        }
        self.position += 1;
        let expr = self.choice()?;
        let attrs = if self.peek() == Some(&Token::Punct('{')) {
            self.attrs()?
        } else {
            Vec::new()
        };
        self.eat_punct(';');
        Ok(Rule {
            name,
            modifiers,
            expr,
            attrs,
            line,
        })
    }

    fn choice(&mut self) -> Result<Expr> {
        let mut alternatives = vec![self.sequence()?];
        while self.eat_punct('|') {
            alternatives.push(self.sequence()?);
        }
        Ok(if alternatives.len() == 1 {
            alternatives.remove(0)
        } else {
            Expr::Choice(alternatives)
        })
    }

    fn sequence(&mut self) -> Result<Expr> {
        let mut items = Vec::new();
        while self.at_item_start() {
            items.push(self.item()?);
        }
        Ok(if items.len() == 1 {
            items.remove(0)
        } else {
            Expr::Sequence(items)
        })
    }

    fn at_item_start(&self) -> bool {
        match self.peek() {
            Some(Token::Identifier(_)) => !self.at_rule_start(),
            Some(Token::String { .. } | Token::ExternalStart) => true,
            Some(Token::Punct(char)) => matches!(char, '(' | '[' | '&' | '!'),
            _ => false,
        }
    }

    /// A predicate or a quantified atom.
    fn item(&mut self) -> Result<Expr> {
        if self.eat_punct('&') {
            return Ok(Expr::And(Box::new(self.item()?)));
        }
        if self.eat_punct('!') {
            return Ok(Expr::Not(Box::new(self.item()?)));
        }
        let mut expr = self.atom()?;
        loop {
            expr = if self.eat_punct('?') {
                Expr::Optional(Box::new(expr))
            } else if self.eat_punct('*') {
                Expr::ZeroOrMore(Box::new(expr))
            } else if self.eat_punct('+') {
                Expr::OneOrMore(Box::new(expr))
            } else {
                return Ok(expr);
            };
        }
    }

    fn atom(&mut self) -> Result<Expr> {
        match self.peek().cloned() {
            Some(Token::Identifier(name)) => {
                self.position += 1;
                Ok(Expr::Reference(name))
            }
            Some(Token::String {
                text,
                double_quoted,
            }) => {
                self.position += 1;
                Ok(Expr::Literal {
                    text,
                    double_quoted,
                })
            }
            Some(Token::ExternalStart) => {
                self.position += 1;
                let name = self.identifier()?;
                let mut args = Vec::new();
                while self.peek() != Some(&Token::ExternalEnd) {
                    if !self.at_item_start() {
                        return Err(self.error("an argument or `>>`"));
                    }
                    args.push(self.item()?);
                }
                self.position += 1;
                Ok(Expr::External { name, args })
            }
            Some(Token::Punct('(')) => {
                self.position += 1;
                let expr = self.choice()?;
                self.expect_punct(')')?;
                Ok(expr)
            }
            Some(Token::Punct('[')) => {
                self.position += 1;
                let expr = self.choice()?;
                self.expect_punct(']')?;
                Ok(Expr::Optional(Box::new(expr)))
            }
            _ => Err(self.error("an expression")),
        }
    }

    fn attrs(&mut self) -> Result<Vec<Attr>> {
        self.expect_punct('{')?;
        let mut attrs = Vec::new();
        while !self.eat_punct('}') {
            if self.eat_punct(';') {
                continue;
            }
            let name = self.identifier()?;
            let pattern = if self.eat_punct('(') {
                let pattern = match self.peek().cloned() {
                    Some(Token::String { text, .. }) => text,
                    _ => return Err(self.error("an attribute pattern")),
                };
                self.position += 1;
                self.expect_punct(')')?;
                Some(pattern)
            } else {
                None
            };
            self.expect_punct('=')?;
            let value = self.attr_value()?;
            attrs.push(Attr {
                name,
                pattern,
                value,
            });
        }
        Ok(attrs)
    }

    fn attr_value(&mut self) -> Result<AttrValue> {
        let value = match self.peek().cloned() {
            Some(Token::String {
                text,
                double_quoted,
            }) => AttrValue::String {
                text,
                double_quoted,
            },
            Some(Token::Number(number)) => AttrValue::Number(number),
            Some(Token::Identifier(name)) => match name.as_str() {
                "true" => AttrValue::Bool(true),
                "false" => AttrValue::Bool(false),
                _ => AttrValue::Identifier(name),
            },
            Some(Token::Punct('[')) => {
                self.position += 1;
                let mut entries = Vec::new();
                while !self.eat_punct(']') {
                    if self.eat_punct(',') || self.eat_punct(';') {
                        continue;
                    }
                    let name = match (self.peek(), self.peek_at(1)) {
                        (Some(Token::Identifier(name)), Some(Token::Punct('='))) => {
                            let name = name.clone();
                            self.position += 2;
                            Some(name)
                        }
                        _ => None,
                    };
                    let value = self.attr_value()?;
                    entries.push(ListEntry { name, value });
                }
                return Ok(AttrValue::List(entries));
            }
            _ => return Err(self.error("an attribute value")),
        };
        self.position += 1;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_attributes() {
        let file = parse(
            r#"
            {
                tokens = [ LBRACE = '{' SEMI = ';' ]
                extends("(.+Expr)") = Expr
                generateTokenAccessors=true
            }
            // comment
            File ::= Item* <<eof>>
            private meta list ::= <<param>> (',' <<param>>)* ','? { pin = 1 }
            upper Item ::= fn identifier [ '(' ')' ] !'{' &(';' | x) {
              pin = 'identifier'
              hooks = [ leftBinder = "ADJACENT_LINE_COMMENTS" ]
              implements = [ "a.B" /* "c.D" */ "e.F" ]
            }
            Empty ::=
            Call ::= <<list (A | B)>> <<any <<param>>>>
            "#,
        )
        .unwrap();
        assert_eq!(file.attrs.len(), 3);
        assert_eq!(file.attrs[1].pattern.as_deref(), Some("(.+Expr)"));
        let names: Vec<_> = file.rules.iter().map(|rule| rule.name.as_str()).collect();
        assert_eq!(names, ["File", "list", "Item", "Empty", "Call"]);
        assert_eq!(file.rules[1].modifiers, [Modifier::Private, Modifier::Meta]);
        assert_eq!(
            file.rules[1].expr.to_string(),
            "<<param>> (',' <<param>>)* ','?"
        );
        let item = &file.rules[2];
        assert_eq!(
            item.expr.to_string(),
            "fn identifier ('(' ')')? !'{' &(';' | x)"
        );
        assert_eq!(
            item.attr("implements").unwrap().as_text_list(),
            ["a.B", "e.F"]
        );
        assert_eq!(file.rules[3].expr, Expr::Sequence(Vec::new()));
        assert_eq!(
            file.rules[4].expr.to_string(),
            "<<list (A | B)>> <<any <<param>>>>"
        );
    }

    #[test]
    fn empty_groups() {
        let file = parse("A ::= () (';' | x) !()").unwrap();
        let expr = &file.rules[0].expr;
        assert_eq!(expr.to_string(), "() (';' | x) !()");
        assert_eq!(expr.children()[0], Expr::Sequence(Vec::new()));
    }

    #[test]
    fn syntax_errors_are_reported() {
        assert!(parse("A ::= (B").is_err());
        assert!(parse("A ::= B { pin = }").is_err());
        assert!(parse("A ::= 'x").is_err());
    }
}
