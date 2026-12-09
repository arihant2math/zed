//! Decoding of ANSI escape sequences in process output into text chunks with attributes,
//! mirroring IntelliJ's `AnsiEscapeDecoder`.

use std::fmt::Write;

use rover_base::openapiext::ProcessOutputType;

const ESC: char = '\u{1b}';

/// An indexed (`0..=255`) terminal color.
pub type AnsiColor = u8;

/// The graphic rendition state of a terminal, as set by SGR escape sequences.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct AnsiTextAttributes {
    pub is_bold: bool,
    pub is_faint: bool,
    pub is_italic: bool,
    pub is_underline: bool,
    pub is_blink: bool,
    pub is_inverse: bool,
    pub is_hidden: bool,
    pub is_strikethrough: bool,
    pub foreground: Option<AnsiColor>,
    pub background: Option<AnsiColor>,
}

impl AnsiTextAttributes {
    /// The SGR escape sequence which sets exactly these attributes on a reset terminal.
    pub fn escape_sequence(&self) -> String {
        let mut result = String::from("\u{1b}[0");
        let flags = [
            (self.is_bold, 1),
            (self.is_faint, 2),
            (self.is_italic, 3),
            (self.is_underline, 4),
            (self.is_blink, 5),
            (self.is_inverse, 7),
            (self.is_hidden, 8),
            (self.is_strikethrough, 9),
        ];
        for (_, code) in flags.into_iter().filter(|(set, _)| *set) {
            let _ = write!(result, ";{code}");
        }
        if let Some(background) = self.background {
            let _ = write!(result, ";48;5;{background}");
        }
        if let Some(foreground) = self.foreground {
            let _ = write!(result, ";38;5;{foreground}");
        }
        result.push('m');
        result
    }

    fn apply_sgr(&mut self, params: &str) {
        let mut codes = params.split(';').map(|it| {
            if it.is_empty() {
                Some(0)
            } else {
                it.parse::<u32>().ok()
            }
        });
        while let Some(code) = codes.next() {
            let Some(code) = code else { continue };
            match code {
                0 => *self = AnsiTextAttributes::default(),
                1 => self.is_bold = true,
                2 => self.is_faint = true,
                3 => self.is_italic = true,
                4 => self.is_underline = true,
                5 | 6 => self.is_blink = true,
                7 => self.is_inverse = true,
                8 => self.is_hidden = true,
                9 => self.is_strikethrough = true,
                21 | 22 => {
                    self.is_bold = false;
                    self.is_faint = false;
                }
                23 => self.is_italic = false,
                24 => self.is_underline = false,
                25 => self.is_blink = false,
                27 => self.is_inverse = false,
                28 => self.is_hidden = false,
                29 => self.is_strikethrough = false,
                30..=37 => self.foreground = Some((code - 30) as AnsiColor),
                38 => self.foreground = extended_color(&mut codes).or(self.foreground),
                39 => self.foreground = None,
                40..=47 => self.background = Some((code - 40) as AnsiColor),
                48 => self.background = extended_color(&mut codes).or(self.background),
                49 => self.background = None,
                90..=97 => self.foreground = Some((code - 90 + 8) as AnsiColor),
                100..=107 => self.background = Some((code - 100 + 8) as AnsiColor),
                _ => {}
            }
        }
    }
}

/// Parses the arguments of an extended color (`38;5;n` or `38;2;r;g;b`). Only indexed colors are
/// supported; true colors are consumed and ignored.
fn extended_color(codes: &mut impl Iterator<Item = Option<u32>>) -> Option<AnsiColor> {
    match codes.next()?? {
        5 => codes.next()?.and_then(|it| AnsiColor::try_from(it).ok()),
        2 => {
            codes.next();
            codes.next();
            codes.next();
            None
        }
        _ => None,
    }
}

/// Splits process output into chunks of text with the same attributes, removing escape
/// sequences. The terminal state is kept per output stream across calls.
#[derive(Debug, Clone, Default)]
pub struct AnsiEscapeDecoder {
    stdout_attributes: AnsiTextAttributes,
    stderr_attributes: AnsiTextAttributes,
}

impl AnsiEscapeDecoder {
    pub fn escape_text(
        &mut self,
        text: &str,
        output_type: ProcessOutputType,
        text_acceptor: &mut dyn FnMut(&str, &AnsiTextAttributes),
    ) {
        let attributes = match output_type {
            ProcessOutputType::Stdout => &mut self.stdout_attributes,
            ProcessOutputType::Stderr => &mut self.stderr_attributes,
        };
        let mut pos = 0;
        while let Some(offset) = text[pos..].find(ESC) {
            let esc_start = pos + offset;
            if pos < esc_start {
                text_acceptor(&text[pos..esc_start], attributes);
            }
            let Some((esc_end, sgr_params)) = parse_escape_sequence(text, esc_start) else {
                // An incomplete escape sequence is shown as is
                pos = esc_start;
                break;
            };
            if let Some(params) = sgr_params {
                attributes.apply_sgr(params);
            }
            pos = esc_end;
        }
        if pos < text.len() {
            text_acceptor(&text[pos..], attributes);
        }
    }
}

/// Finds the end of the escape sequence starting at `start`, returning it together with the
/// parameters if it is an SGR (`ESC [ ... m`) sequence.
fn parse_escape_sequence(text: &str, start: usize) -> Option<(usize, Option<&str>)> {
    let rest = &text[start + ESC.len_utf8()..];
    let mut chars = rest.char_indices();
    let (_, kind) = chars.next()?;
    let body_start = start + ESC.len_utf8() + kind.len_utf8();
    if kind != '[' {
        return Some((body_start, None));
    }
    for (index, c) in chars {
        if ('\u{40}'..='\u{7e}').contains(&c) {
            let end = start + ESC.len_utf8() + index;
            let params = (c == 'm').then(|| &text[body_start..end]);
            return Some((end + c.len_utf8(), params));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(decoder: &mut AnsiEscapeDecoder, text: &str) -> Vec<(String, String)> {
        let mut chunks = Vec::new();
        decoder.escape_text(text, ProcessOutputType::Stdout, &mut |text, attributes| {
            chunks.push((text.to_owned(), attributes.escape_sequence()))
        });
        chunks
    }

    #[test]
    fn chunks() {
        let mut decoder = AnsiEscapeDecoder::default();
        assert_eq!(
            decode(&mut decoder, "a\u{1b}[1;31mb\u{1b}[2Kc\u{1b}[0md"),
            [
                ("a".to_owned(), "\u{1b}[0m".to_owned()),
                ("b".to_owned(), "\u{1b}[0;1;38;5;1m".to_owned()),
                ("c".to_owned(), "\u{1b}[0;1;38;5;1m".to_owned()),
                ("d".to_owned(), "\u{1b}[0m".to_owned()),
            ]
        );
    }

    #[test]
    fn state_is_kept_between_calls() {
        let mut decoder = AnsiEscapeDecoder::default();
        decode(&mut decoder, "\u{1b}[44m");
        assert_eq!(
            decode(&mut decoder, "x"),
            [("x".to_owned(), "\u{1b}[0;48;5;4m".to_owned())]
        );
        let mut stderr = Vec::new();
        decoder.escape_text("y", ProcessOutputType::Stderr, &mut |text, attributes| {
            stderr.push((text.to_owned(), *attributes))
        });
        assert_eq!(stderr, [("y".to_owned(), AnsiTextAttributes::default())]);
    }

    #[test]
    fn incomplete_sequence() {
        let mut decoder = AnsiEscapeDecoder::default();
        assert_eq!(
            decode(&mut decoder, "a\u{1b}[3"),
            [
                ("a".to_owned(), "\u{1b}[0m".to_owned()),
                ("\u{1b}[3".to_owned(), "\u{1b}[0m".to_owned()),
            ]
        );
    }

    #[test]
    fn sgr() {
        let mut attributes = AnsiTextAttributes::default();
        attributes.apply_sgr("1;4;38;5;200;48;2;1;2;3;97");
        assert_eq!(attributes.escape_sequence(), "\u{1b}[0;1;4;38;5;15m");
        attributes.apply_sgr("22;24;39;102");
        assert_eq!(attributes.escape_sequence(), "\u{1b}[0;48;5;10m");
        attributes.apply_sgr("");
        assert_eq!(attributes, AnsiTextAttributes::default());
    }
}
