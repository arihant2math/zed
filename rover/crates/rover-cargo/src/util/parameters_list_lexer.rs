//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/ParametersListLexer.kt

/// Splits a command line into whitespace-separated tokens, keeping quoted parts (and the quotes
/// themselves) intact. Offsets are byte offsets into the text.
#[derive(Debug, Clone)]
pub struct ParametersListLexer<'a> {
    text: &'a str,
    token_start: Option<usize>,
    index: usize,
}

impl<'a> ParametersListLexer<'a> {
    pub fn new(text: &'a str) -> ParametersListLexer<'a> {
        ParametersListLexer {
            text,
            token_start: None,
            index: 0,
        }
    }

    pub fn token_start(&self) -> usize {
        self.token_start
            .expect("invariant: `next_token` returned true before")
    }

    pub fn token_end(&self) -> usize {
        debug_assert!(self.token_start.is_some());
        self.index
    }

    pub fn current_token(&self) -> &'a str {
        &self.text[self.token_start()..self.index]
    }

    pub fn next_token(&mut self) -> bool {
        let bytes = self.text.as_bytes();
        let mut i = self.index;

        while let Some(c) = self.text[i..].chars().next() {
            if !c.is_whitespace() {
                break;
            }
            i += c.len_utf8();
        }

        if i == self.text.len() {
            return false;
        }

        self.token_start = Some(i);
        let mut is_in_quote = false;

        while let Some(c) = self.text[i..].chars().next() {
            if !is_in_quote && c.is_whitespace() {
                break;
            }
            match c {
                '\\' if bytes.get(i + 1) == Some(&b'"') => i += 2,
                '"' => {
                    i += 1;
                    is_in_quote = !is_in_quote;
                }
                _ => i += c.len_utf8(),
            }
        }

        self.index = i;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<(&str, usize, usize)> {
        let mut lexer = ParametersListLexer::new(text);
        let mut result = Vec::new();
        while lexer.next_token() {
            result.push((
                lexer.current_token(),
                lexer.token_start(),
                lexer.token_end(),
            ));
        }
        result
    }

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(
            tokens("  run --bin\tfoo  "),
            [("run", 2, 5), ("--bin", 6, 11), ("foo", 12, 15)]
        );
        assert!(tokens("").is_empty());
        assert!(tokens("   ").is_empty());
    }

    #[test]
    fn keeps_quotes() {
        assert_eq!(
            tokens(r#"test "a b" c"d e"f"#),
            [("test", 0, 4), (r#""a b""#, 5, 10), (r#"c"d e"f"#, 11, 18)]
        );
    }

    #[test]
    fn escaped_quotes() {
        assert_eq!(
            tokens(r#"a\"b c "x\" y" z"#),
            [
                (r#"a\"b"#, 0, 4),
                ("c", 5, 6),
                (r#""x\" y""#, 7, 14),
                ("z", 15, 16)
            ]
        );
    }

    #[test]
    fn unterminated_quote() {
        assert_eq!(tokens(r#"a "b c"#), [("a", 0, 1), (r#""b c"#, 2, 6)]);
    }

    #[test]
    fn non_ascii() {
        assert_eq!(tokens("ä ö"), [("ä", 0, 2), ("ö", 3, 5)]);
    }
}
