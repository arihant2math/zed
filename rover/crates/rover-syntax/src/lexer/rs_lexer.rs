//! Ported from intellij-rust: src/main/grammars/RustLexer.flex
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/lexer/RsLexer.kt

use rover_base::text::{TextRange, TextSize};
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::generated::SyntaxKind::{self, *};
use crate::lexer::Lexer;

/// The Rust lexer, a hand-written equivalent of the JFlex lexer generated from `RustLexer.flex`.
///
/// It follows JFlex semantics exactly: at every position the longest match among the rules
/// wins, and ties are resolved in favour of the rule listed first in the grammar. Every token
/// ends in the initial state, so lexing can be restarted at any token boundary.
#[derive(Debug, Clone, Default)]
pub struct RsLexer<'a> {
    buffer: &'a str,
    buffer_end: usize,
    token_start: usize,
    token_end: usize,
    token_type: Option<SyntaxKind>,
}

impl<'a> RsLexer<'a> {
    pub fn new(text: &'a str) -> RsLexer<'a> {
        let mut lexer = RsLexer::default();
        lexer.start_text(text);
        lexer
    }

    fn locate_token(&mut self) {
        if self.token_start >= self.buffer_end {
            self.token_end = self.token_start;
            self.token_type = None;
            return;
        }
        let (kind, end) = next_token(&self.buffer[..self.buffer_end], self.token_start);
        self.token_type = Some(kind);
        self.token_end = end;
    }
}

impl<'a> Lexer<'a> for RsLexer<'a> {
    type TokenType = SyntaxKind;

    fn start(
        &mut self,
        buffer: &'a str,
        start_offset: usize,
        end_offset: usize,
        _initial_state: u32,
    ) {
        self.buffer = buffer;
        self.buffer_end = end_offset;
        self.token_start = start_offset;
        self.locate_token();
    }

    fn state(&self) -> u32 {
        0
    }

    fn token_type(&self) -> Option<SyntaxKind> {
        self.token_type
    }

    fn token_start(&self) -> usize {
        self.token_start
    }

    fn token_end(&self) -> usize {
        self.token_end
    }

    fn advance(&mut self) {
        self.token_start = self.token_end;
        self.locate_token();
    }

    fn buffer_sequence(&self) -> &'a str {
        self.buffer
    }

    fn buffer_end(&self) -> usize {
        self.buffer_end
    }
}

/// A token produced by [`RsLexer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token {
    pub kind: SyntaxKind,
    pub range: TextRange,
}

impl Iterator for RsLexer<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let kind = self.token_type?;
        let range = TextRange::new(
            TextSize::from(self.token_start as u32),
            TextSize::from(self.token_end as u32),
        );
        self.advance();
        Some(Token { kind, range })
    }
}

/// Splits `text` into lexemes (kind and length), the input format of `PsiBuilder`.
pub fn lex(text: &str) -> Vec<(SyntaxKind, TextSize)> {
    RsLexer::new(text)
        .map(|token| (token.kind, token.range.len()))
        .collect()
}

/// Lexes the token starting at `start` (which must be a char boundary before the end of
/// `text`) and returns its kind and end offset.
pub(crate) fn next_token(text: &str, start: usize) -> (SyntaxKind, usize) {
    let cursor = Cursor { text, start };
    let c = cursor
        .char_at(start)
        .expect("token start inside the buffer");
    match c {
        '#' => match cursor.shebang_end() {
            Some(end) => (SHEBANG_LINE, end),
            None => (SHA, start + 1),
        },
        '\'' => cursor.lifetime_or_char(),
        '{' => (LBRACE, start + 1),
        '}' => (RBRACE, start + 1),
        '[' => (LBRACK, start + 1),
        ']' => (RBRACK, start + 1),
        '(' => (LPAREN, start + 1),
        ')' => (RPAREN, start + 1),
        ':' => cursor.punct(COLON, &[("::", COLONCOLON)]),
        ';' => (SEMICOLON, start + 1),
        ',' => (COMMA, start + 1),
        '.' => cursor.punct(
            DOT,
            &[("...", DOTDOTDOT), ("..=", DOTDOTEQ), ("..", DOTDOT)],
        ),
        '=' => cursor.punct(EQ, &[("==", EQEQ), ("=>", FAT_ARROW)]),
        '!' => cursor.punct(EXCL, &[("!=", EXCLEQ)]),
        '+' => cursor.punct(PLUS, &[("+=", PLUSEQ)]),
        '-' => cursor.punct(MINUS, &[("-=", MINUSEQ), ("->", ARROW)]),
        '|' => cursor.punct(OR, &[("|=", OREQ)]),
        '&' => cursor.punct(AND, &[("&=", ANDEQ)]),
        '<' => (LT, start + 1),
        '^' => cursor.punct(XOR, &[("^=", XOREQ)]),
        '*' => cursor.punct(MUL, &[("*=", MULEQ)]),
        '%' => cursor.punct(REM, &[("%=", REMEQ)]),
        '>' => (GT, start + 1),
        '?' => (Q, start + 1),
        '~' => (T, start + 1),
        '@' => (AT, start + 1),
        '$' => (DOLLAR, start + 1),
        '/' => cursor.slash(),
        '"' => (STRING_LITERAL, cursor.string_literal_end(start)),
        ' ' | '\t' | '\n' | '\r' => cursor.whitespace_or_doc_comment(),
        '0'..='9' => (INTEGER_LITERAL, cursor.int_literal_end()),
        c if c == '_' || is_xid_start(c) => cursor.word(),
        c => (BAD_CHARACTER, start + c.len_utf8()),
    }
}

/// Whether JFlex's `.` matches `c`.
fn is_dot_char(c: char) -> bool {
    !matches!(
        c,
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn is_line_ws(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn is_ident_start(c: char) -> bool {
    c == '_' || is_xid_start(c)
}

fn is_hex_digit(c: char) -> bool {
    c.is_ascii_hexdigit()
}

fn keyword_kind(word: &str) -> Option<SyntaxKind> {
    Some(match word {
        "true" | "false" => BOOL_LITERAL,
        "as" => AS,
        "box" => BOX,
        "break" => BREAK,
        "const" => CONST,
        "continue" => CONTINUE,
        "crate" => CRATE,
        "else" => ELSE,
        "enum" => ENUM,
        "extern" => EXTERN,
        "fn" => FN,
        "for" => FOR,
        "if" => IF,
        "impl" => IMPL,
        "in" => IN,
        "let" => LET,
        "loop" => LOOP,
        "macro" => MACRO_KW,
        "match" => MATCH,
        "mod" => MOD,
        "move" => MOVE,
        "mut" => MUT,
        "pub" => PUB,
        "ref" => REF,
        "return" => RETURN,
        "Self" => CSELF,
        "self" => SELF,
        "static" => STATIC,
        "struct" => STRUCT,
        "super" => SUPER,
        "trait" => TRAIT,
        "type" => TYPE_KW,
        "unsafe" => UNSAFE,
        "use" => USE,
        "where" => WHERE,
        "while" => WHILE,
        "yield" => YIELD,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Cursor<'a> {
    text: &'a str,
    start: usize,
}

impl<'a> Cursor<'a> {
    fn char_at(&self, pos: usize) -> Option<char> {
        self.text.get(pos..)?.chars().next()
    }

    fn starts_with_at(&self, pos: usize, prefix: &str) -> bool {
        self.text
            .get(pos..)
            .is_some_and(|rest| rest.starts_with(prefix))
    }

    /// The end of the longest run of chars satisfying `predicate` starting at `pos`.
    fn skip_while(&self, pos: usize, predicate: impl Fn(char) -> bool) -> usize {
        let rest = &self.text[pos..];
        pos + rest
            .char_indices()
            .find(|&(_, c)| !predicate(c))
            .map_or(rest.len(), |(index, _)| index)
    }

    /// Like `skip_while(pos, is_xid_continue)`, with a fast path for ASCII.
    fn skip_xid_continue(&self, pos: usize) -> usize {
        let bytes = self.text.as_bytes();
        let mut end = pos;
        while let Some(&byte) = bytes.get(end) {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                end += 1;
            } else if byte.is_ascii() {
                return end;
            } else {
                return self.skip_while(end, is_xid_continue);
            }
        }
        end
    }

    fn punct(&self, single: SyntaxKind, longer: &[(&str, SyntaxKind)]) -> (SyntaxKind, usize) {
        longer
            .iter()
            .find(|(text, _)| self.starts_with_at(self.start, text))
            .map_or((single, self.start + 1), |&(text, kind)| {
                (kind, self.start + text.len())
            })
    }

    /// `"#" / "!"[^\[]` at offset 0 starts a shebang line.
    fn shebang_end(&self) -> Option<usize> {
        if self.start != 0 || !self.starts_with_at(1, "!") {
            return None;
        }
        match self.char_at(2) {
            Some(c) if c != '[' => Some(self.text.find(['\r', '\n']).unwrap_or(self.text.len())),
            _ => None,
        }
    }

    /// The end of `IDENTIFIER = ("r#")?[_\p{xidstart}][\p{xidcontinue}]*` at `pos`.
    fn identifier_end(&self, pos: usize) -> Option<usize> {
        if self.starts_with_at(pos, "r#") && self.char_at(pos + 2).is_some_and(is_ident_start) {
            return Some(self.skip_xid_continue(pos + 2));
        }
        match self.char_at(pos) {
            Some(c) if is_ident_start(c) => Some(self.skip_xid_continue(pos)),
            _ => None,
        }
    }

    /// The end of an optional `SUFFIX` at `pos`.
    fn suffix_end(&self, pos: usize) -> usize {
        self.identifier_end(pos).unwrap_or(pos)
    }

    fn lifetime_or_char(&self) -> (SyntaxKind, usize) {
        let char_end = self.char_literal_end(self.start);
        match self.identifier_end(self.start + 1) {
            Some(quote_ident_end) if quote_ident_end >= char_end => {
                (QUOTE_IDENTIFIER, quote_ident_end)
            }
            _ => (CHAR_LITERAL, char_end),
        }
    }

    /// The end of the longest `CHAR_LITERAL` match at `pos`, which must point at a `'`:
    ///
    /// ```text
    /// ( \' ( [^\\\'\r\n] | \\[^\r\n] | "\\x" [a-fA-F0-9]+ | "\\u{" [a-fA-F0-9][a-fA-F0-9_]* "}"? )?
    ///      ( \' {SUFFIX}? | \\ )? )
    /// | ( \' [\p{xidcontinue}]* \' {SUFFIX}? )
    /// ```
    fn char_literal_end(&self, pos: usize) -> usize {
        let body = pos + 1;
        let mut content_ends = vec![body];
        match self.char_at(body) {
            Some('\\') => {
                if let Some(c) = self.char_at(body + 1).filter(|&c| c != '\r' && c != '\n') {
                    content_ends.push(body + 1 + c.len_utf8());
                }
                if self.starts_with_at(body, "\\x")
                    && self.char_at(body + 2).is_some_and(is_hex_digit)
                {
                    content_ends.push(self.skip_while(body + 2, is_hex_digit));
                }
                if self.starts_with_at(body, "\\u{")
                    && self.char_at(body + 3).is_some_and(is_hex_digit)
                {
                    let digits_end = self.skip_while(body + 4, |c| is_hex_digit(c) || c == '_');
                    let end = if self.starts_with_at(digits_end, "}") {
                        digits_end + 1
                    } else {
                        digits_end
                    };
                    content_ends.push(end);
                }
            }
            Some(c) if c != '\'' && c != '\r' && c != '\n' => {
                content_ends.push(body + c.len_utf8())
            }
            _ => {}
        }
        let first_alternative = content_ends
            .into_iter()
            .map(|end| match self.char_at(end) {
                Some('\'') => self.suffix_end(end + 1),
                Some('\\') => end + 1,
                _ => end,
            })
            .max()
            .unwrap_or(body);
        let word_end = self.skip_xid_continue(body);
        let second_alternative = if self.starts_with_at(word_end, "'") {
            self.suffix_end(word_end + 1)
        } else {
            0
        };
        first_alternative.max(second_alternative)
    }

    /// The end of `STRING_LITERAL = \" ( [^\\\"] | \\[^] )* ( \" {SUFFIX}? | \\ )?` at `pos`.
    fn string_literal_end(&self, pos: usize) -> usize {
        let bytes = self.text.as_bytes();
        let mut index = pos + 1;
        while index < bytes.len() {
            match bytes[index] {
                b'\\' => {
                    index += 1;
                    if let Some(c) = self.char_at(index) {
                        index += c.len_utf8();
                    }
                }
                b'"' => return self.suffix_end(index + 1),
                _ => index += 1,
            }
        }
        self.text.len()
    }

    /// The end of an `INT_LITERAL` at the current position.
    ///
    /// ```text
    /// INT_LITERAL = ( {DEC_LITERAL} | {HEX_LITERAL} | {OCT_LITERAL} | {BIN_LITERAL} ) {EXPONENT}? {SUFFIX}?
    /// ```
    ///
    /// The regex is ambiguous (`0b12` is both a binary literal and `0` with the suffix `b12`), so
    /// it is matched by simulating its NFA and keeping the last accepting position.
    fn int_literal_end(&self) -> usize {
        let mut states = NumberStates::START;
        let mut last_accept = self.start;
        for (index, c) in self.text[self.start..].char_indices() {
            states = states.step(c);
            if states.is_empty() {
                break;
            }
            if states.is_accepting() {
                last_accept = self.start + index + c.len_utf8();
            }
        }
        last_accept
    }

    /// Whitespace, or an `INNER_EOL_DOC` / `EOL_DOC_LINE` rule whose match starts with
    /// horizontal whitespace and is longer than the whitespace run.
    fn whitespace_or_doc_comment(&self) -> (SyntaxKind, usize) {
        let ws_end = self.skip_while(self.start, |c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        let line_ws_end = self.skip_while(self.start, is_line_ws);
        if line_ws_end == ws_end
            && let Some(doc) = self.eol_doc_comment(line_ws_end)
        {
            return doc;
        }
        (WHITE_SPACE, ws_end)
    }

    /// Tries `INNER_EOL_DOC` and `EOL_DOC_LINE` for a token whose comment text (after leading
    /// horizontal whitespace) starts at `slashes`.
    fn eol_doc_comment(&self, slashes: usize) -> Option<(SyntaxKind, usize)> {
        if self.starts_with_at(slashes, "//!") {
            return Some((INNER_EOL_DOC_COMMENT, self.inner_eol_doc_end(slashes)));
        }
        let line_end = self.eol_doc_line_end(slashes)?;
        Some((OUTER_EOL_DOC_COMMENT, self.outer_eol_doc_end(line_end)))
    }

    fn line_end(&self, pos: usize) -> usize {
        self.skip_while(pos, is_dot_char)
    }

    /// The end of the `{EOL_WS}` at `pos`, if any.
    fn eol_end(&self, pos: usize) -> Option<usize> {
        if self.starts_with_at(pos, "\r\n") {
            Some(pos + 2)
        } else if self.starts_with_at(pos, "\r") || self.starts_with_at(pos, "\n") {
            Some(pos + 1)
        } else {
            None
        }
    }

    /// `INNER_EOL_DOC = ({LINE_WS}*"//!".*{EOL_WS})*({LINE_WS}*"//!".*)`
    fn inner_eol_doc_end(&self, slashes: usize) -> usize {
        let mut end = self.line_end(slashes);
        while let Some(next_line) = self.eol_end(end) {
            let next_slashes = self.skip_while(next_line, is_line_ws);
            if !self.starts_with_at(next_slashes, "//!") {
                break;
            }
            end = self.line_end(next_slashes);
        }
        end
    }

    /// The end of `"///".*` minus `"////".*` (the part of `EOL_DOC_LINE` after the leading
    /// whitespace) at `pos`.
    fn eol_doc_line_end(&self, pos: usize) -> Option<usize> {
        if !self.starts_with_at(pos, "///") {
            return None;
        }
        if self.starts_with_at(pos, "////") {
            Some(pos + 3)
        } else {
            Some(self.line_end(pos))
        }
    }

    /// The `IN_OUTER_EOL_COMMENT` state: glues following `///` lines to the comment.
    fn outer_eol_doc_end(&self, first_line_end: usize) -> usize {
        let mut end = first_line_end;
        while let Some(next_line) = self.eol_end(end) {
            let next_slashes = self.skip_while(next_line, is_line_ws);
            if self.starts_with_at(next_slashes, "////")
                || !self.starts_with_at(next_slashes, "///")
            {
                break;
            }
            end = self.line_end(next_slashes);
        }
        end
    }

    fn slash(&self) -> (SyntaxKind, usize) {
        let start = self.start;
        if self.starts_with_at(start, "/*") {
            return self.block_comment();
        }
        if self.starts_with_at(start, "////") {
            return (EOL_COMMENT, self.line_end(start));
        }
        if let Some(doc) = self.eol_doc_comment(start) {
            return doc;
        }
        if self.starts_with_at(start, "//") {
            return (EOL_COMMENT, self.line_end(start));
        }
        self.punct(DIV, &[("/=", DIVEQ)])
    }

    /// The `IN_BLOCK_COMMENT` state with nesting, followed by `imbueBlockComment`.
    fn block_comment(&self) -> (SyntaxKind, usize) {
        let bytes = self.text.as_bytes();
        let mut level = 0usize;
        let mut index = self.start;
        let end = loop {
            if index >= bytes.len() {
                break bytes.len();
            }
            if bytes[index..].starts_with(b"/*") {
                level += 1;
                index += 2;
            } else if bytes[index..].starts_with(b"*/") {
                level -= 1;
                index += 2;
                if level == 0 {
                    break index;
                }
            } else {
                index += 1;
            }
        };
        let comment = &bytes[self.start..end];
        let kind = match comment.get(2) {
            Some(b'!') => INNER_BLOCK_DOC_COMMENT,
            Some(b'*') if comment.len() == 3 || !matches!(comment[3], b'*' | b'/') => {
                OUTER_BLOCK_DOC_COMMENT
            }
            _ => BLOCK_COMMENT,
        };
        (kind, end)
    }

    /// Identifiers, keywords, and the literals starting with a letter (`b'x'`, `b"x"`,
    /// `c"x"`, `r"x"`, `br"x"`, `cr"x"`).
    fn word(&self) -> (SyntaxKind, usize) {
        let start = self.start;
        let mut best = (IDENTIFIER, self.identifier_end(start).unwrap_or(start + 1));
        if best.1 == start + 1 && self.starts_with_at(start, "_") {
            best.0 = UNDERSCORE;
        }
        if let Some(kind) = keyword_kind(&self.text[start..best.1]) {
            best.0 = kind;
        }
        let mut consider = |kind: SyntaxKind, end: usize| {
            if end > best.1 {
                best = (kind, end);
            }
        };
        let rest = &self.text[start..];
        if rest.starts_with("b'") {
            consider(BYTE_LITERAL, self.char_literal_end(start + 1));
        }
        if rest.starts_with("b\"") {
            consider(BYTE_STRING_LITERAL, self.string_literal_end(start + 1));
        }
        if rest.starts_with("c\"") {
            consider(CSTRING_LITERAL, self.string_literal_end(start + 1));
        }
        let raw_prefix_len = if rest.starts_with("br") || rest.starts_with("cr") {
            2
        } else if rest.starts_with('r') {
            1
        } else {
            0
        };
        if raw_prefix_len > 0 {
            let hashes_start = start + raw_prefix_len;
            let hashes_end = self.skip_while(hashes_start, |c| c == '#');
            if self.starts_with_at(hashes_end, "\"") {
                let kind = match rest.as_bytes()[0] {
                    b'b' => RAW_BYTE_STRING_LITERAL,
                    b'c' => RAW_CSTRING_LITERAL,
                    _ => RAW_STRING_LITERAL,
                };
                if hashes_end + 1 > best.1 {
                    best = (
                        kind,
                        self.raw_literal_end(hashes_end + 1, hashes_end - hashes_start),
                    );
                }
            } else if hashes_end > hashes_start {
                consider(BAD_CHARACTER, hashes_end);
            }
        }
        best
    }

    /// The `IN_RAW_LITERAL` and `IN_RAW_LITERAL_SUFFIX` states, starting after the opening
    /// quote.
    fn raw_literal_end(&self, content_start: usize, sha_stride: usize) -> usize {
        let bytes = self.text.as_bytes();
        let mut index = content_start;
        while index < bytes.len() {
            if bytes[index] == b'"' {
                let hashes_end = self.skip_while(index + 1, |c| c == '#');
                if hashes_end - (index + 1) >= sha_stride {
                    return self.suffix_end(index + 1 + sha_stride);
                }
                index = hashes_end;
            } else {
                index += 1;
            }
        }
        bytes.len()
    }
}

/// The NFA of `INT_LITERAL`, one bit per state.
#[derive(Clone, Copy, PartialEq, Eq)]
struct NumberStates(u16);

impl NumberStates {
    /// Before the first char.
    const START: NumberStates = NumberStates(1 << 0);
    /// After a leading `0`, which may start a radix prefix.
    const ZERO: u16 = 1 << 1;
    /// Inside the digits of a decimal literal.
    const DEC: u16 = 1 << 2;
    const HEX: u16 = 1 << 3;
    const OCT: u16 = 1 << 4;
    const BIN: u16 = 1 << 5;
    /// After the `e` of an exponent.
    const EXP_E: u16 = 1 << 6;
    /// After the sign of an exponent.
    const EXP_SIGN: u16 = 1 << 7;
    const EXP_DIGITS: u16 = 1 << 8;
    /// After the `r` of a suffix, which may continue as `r#`.
    const SUFFIX_R: u16 = 1 << 9;
    /// After the `r#` of a suffix.
    const SUFFIX_RAW: u16 = 1 << 10;
    const SUFFIX: u16 = 1 << 11;

    const DIGITS: u16 = Self::DEC | Self::HEX | Self::OCT | Self::BIN;
    const ACCEPTING: u16 = Self::DIGITS | Self::EXP_DIGITS | Self::SUFFIX | Self::SUFFIX_R;

    fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn is_accepting(self) -> bool {
        self.0 & Self::ACCEPTING != 0
    }

    fn has(self, state: u16) -> bool {
        self.0 & state != 0
    }

    fn step(self, c: char) -> NumberStates {
        let mut next = 0;
        if self.has(Self::START.0) && c.is_ascii_digit() {
            next |= Self::DEC;
            if c == '0' {
                next |= Self::ZERO;
            }
        }
        if self.has(Self::ZERO) {
            match c {
                'x' => next |= Self::HEX,
                'o' => next |= Self::OCT,
                'b' => next |= Self::BIN,
                _ => {}
            }
        }
        if self.has(Self::DEC) && (c.is_ascii_digit() || c == '_') {
            next |= Self::DEC;
        }
        if self.has(Self::HEX) && (is_hex_digit(c) || c == '_') {
            next |= Self::HEX;
        }
        if self.has(Self::OCT) && matches!(c, '0'..='7' | '_') {
            next |= Self::OCT;
        }
        if self.has(Self::BIN) && matches!(c, '0' | '1' | '_') {
            next |= Self::BIN;
        }
        if self.has(Self::DIGITS) && matches!(c, 'e' | 'E') {
            next |= Self::EXP_E;
        }
        if self.has(Self::EXP_E) && matches!(c, '+' | '-') {
            next |= Self::EXP_SIGN;
        }
        if self.has(Self::EXP_E | Self::EXP_SIGN | Self::EXP_DIGITS)
            && (c.is_ascii_digit() || c == '_')
        {
            next |= Self::EXP_DIGITS;
        }
        if self.has(Self::DIGITS | Self::EXP_DIGITS) && is_ident_start(c) {
            next |= if c == 'r' {
                Self::SUFFIX_R
            } else {
                Self::SUFFIX
            };
        }
        if self.has(Self::SUFFIX_R) {
            if c == '#' {
                next |= Self::SUFFIX_RAW;
            } else if is_xid_continue(c) {
                next |= Self::SUFFIX;
            }
        }
        if self.has(Self::SUFFIX_RAW) && is_ident_start(c) {
            next |= Self::SUFFIX;
        }
        if self.has(Self::SUFFIX) && is_xid_continue(c) {
            next |= Self::SUFFIX;
        }
        NumberStates(next)
    }
}
