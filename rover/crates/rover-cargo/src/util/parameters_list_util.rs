//! Command line parsing compatible with IntelliJ's `ParametersListUtil`.

pub struct ParametersListUtil;

impl ParametersListUtil {
    /// Splits `parameter_string` on unquoted whitespace, removing double quotes. `\"` is an
    /// escaped quote; empty parameters are only kept when given as `""`.
    pub fn parse(parameter_string: &str) -> Vec<String> {
        ParametersListUtil::parse_with(parameter_string, false, false, false)
    }

    pub fn parse_with(
        parameter_string: &str,
        keep_quotes: bool,
        support_single_quotes: bool,
        keep_empty_parameters: bool,
    ) -> Vec<String> {
        let text = if keep_empty_parameters {
            parameter_string
        } else {
            parameter_string.trim()
        };
        let mut params = Vec::new();
        if text.is_empty() {
            return params;
        }

        let is_quote = |c: char| c == '"' || support_single_quotes && c == '\'';
        let mut token = String::new();
        let mut current_quote = None;
        let mut escaped_quote = false;
        let mut non_empty = false;

        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if is_quote(c) {
                if !escaped_quote {
                    match current_quote {
                        Some(quote) if quote != c => token.push(c),
                        Some(_) => {
                            current_quote = None;
                            if keep_quotes {
                                token.push(c);
                            }
                        }
                        None => {
                            current_quote = Some(c);
                            non_empty = true;
                            if keep_quotes {
                                token.push(c);
                            }
                        }
                    }
                    continue;
                }
                escaped_quote = false;
            } else if c.is_whitespace() {
                if current_quote.is_none() {
                    if keep_empty_parameters || !token.is_empty() || non_empty {
                        params.push(std::mem::take(&mut token));
                        non_empty = false;
                    }
                    continue;
                }
            } else if c == '\\' && chars.peek().is_some_and(|&next| is_quote(next)) {
                escaped_quote = true;
                if keep_quotes {
                    token.push(c);
                }
                continue;
            }
            token.push(c);
        }

        if keep_empty_parameters || !token.is_empty() || non_empty {
            params.push(token);
        }
        params
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        assert_eq!(ParametersListUtil::parse(""), Vec::<String>::new());
        assert_eq!(ParametersListUtil::parse("  a  b "), ["a", "b"]);
        assert_eq!(ParametersListUtil::parse(r#"a "b c" d"#), ["a", "b c", "d"]);
        assert_eq!(ParametersListUtil::parse(r#"x"y z"w"#), ["xy zw"]);
        assert_eq!(ParametersListUtil::parse(r#"a "" b"#), ["a", "", "b"]);
        assert_eq!(ParametersListUtil::parse(r#"a\"b"#), [r#"a"b"#]);
        assert_eq!(ParametersListUtil::parse(r#"'a b'"#), ["'a", "b'"]);
        assert_eq!(ParametersListUtil::parse(r"a\b"), [r"a\b"]);
    }

    #[test]
    fn parse_with_options() {
        assert_eq!(
            ParametersListUtil::parse_with(r#"'a "b' c"#, false, true, false),
            [r#"a "b"#, "c"]
        );
        assert_eq!(
            ParametersListUtil::parse_with(r#"a "b c""#, true, false, false),
            ["a", r#""b c""#]
        );
        assert_eq!(
            ParametersListUtil::parse_with(" a  b", false, false, true),
            ["", "a", "", "b"]
        );
    }
}
