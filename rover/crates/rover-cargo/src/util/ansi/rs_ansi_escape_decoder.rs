//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/RsAnsiEscapeDecoder.kt

use std::sync::LazyLock;

use regex::{Captures, Regex};
use rover_base::openapiext::ProcessOutputType;

use super::ansi_escape_decoder::{AnsiEscapeDecoder, AnsiTextAttributes};

pub trait AnsiEscapeDecoderExt {
    /// Removes all escape sequences from `text`, keeping only the text itself.
    fn remove_escape_sequences(&mut self, text: &str) -> String;
}

impl AnsiEscapeDecoderExt for AnsiEscapeDecoder {
    fn remove_escape_sequences(&mut self, text: &str) -> String {
        let mut result = String::new();
        self.escape_text(text, ProcessOutputType::Stdout, &mut |chunk, _| {
            result.push_str(chunk)
        });
        result
    }
}

/// An [`AnsiEscapeDecoder`] which converts (quantizes) 8-bit and 24-bit ANSI color escapes to
/// the nearest 3/4-bit ANSI color escapes, since only the 16 standard and high intensity colors
/// are configurable by color schemes.
#[derive(Debug, Clone, Default)]
pub struct RsAnsiEscapeDecoder {
    decoder: AnsiEscapeDecoder,
    is_under_dark_theme: bool,
}

impl RsAnsiEscapeDecoder {
    /// "Control Sequence Initiator"
    pub const CSI: &str = "\u{1b}[";

    pub const ANSI_24_BIT_COLOR_FORMAT: u32 = 2;
    pub const ANSI_8_BIT_COLOR_FORMAT: u32 = 5;

    pub fn new(is_under_dark_theme: bool) -> RsAnsiEscapeDecoder {
        RsAnsiEscapeDecoder {
            decoder: AnsiEscapeDecoder::default(),
            is_under_dark_theme,
        }
    }

    pub fn escape_text(
        &mut self,
        text: &str,
        output_type: ProcessOutputType,
        text_acceptor: &mut dyn FnMut(&str, &AnsiTextAttributes),
    ) {
        let text = RsAnsiEscapeDecoder::quantize_ansi_colors(text, self.is_under_dark_theme);
        self.decoder.escape_text(&text, output_type, text_acceptor);
    }

    pub fn ansi_sgr_re() -> &'static Regex {
        &ANSI_SGR_RE
    }

    /// Parses ANSI SGR codes in `text` and replaces 8-bit and 24-bit colors with the nearest (in
    /// Euclidean space) 4-bit color.
    pub fn quantize_ansi_colors(text: &str, is_under_dark_theme: bool) -> String {
        ANSI_SGR_RE
            .replace_all(text, |captures: &Captures<'_>| {
                let mut raw_attributes = captures[1].split(';');
                let mut result = Vec::new();
                while let Some(raw_attribute) = raw_attributes.next() {
                    let Ok(attribute) = raw_attribute.parse::<u32>() else {
                        continue;
                    };
                    if attribute != ANSI_SET_FOREGROUND_ATTR
                        && attribute != ANSI_SET_BACKGROUND_ATTR
                    {
                        result.push(attribute);
                        continue;
                    }
                    let Some(color) = parse_color(&mut raw_attributes) else {
                        continue;
                    };
                    let ansi_color = get_nearest_ansi_color(color);
                    result.push(get_color_attribute(
                        ansi_color,
                        attribute == ANSI_SET_FOREGROUND_ATTR,
                        is_under_dark_theme,
                    ));
                }
                let attributes: Vec<String> = result.iter().map(u32::to_string).collect();
                format!("{}{}m", RsAnsiEscapeDecoder::CSI, attributes.join(";"))
            })
            .into_owned()
    }
}

static ANSI_SGR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[(\d+(?:;\d+)*)m").expect("valid regex"));

const ANSI_SET_FOREGROUND_ATTR: u32 = 38;
const ANSI_SET_BACKGROUND_ATTR: u32 = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Color {
    red: u32,
    green: u32,
    blue: u32,
}

const fn color(red: u32, green: u32, blue: u32) -> Color {
    Color { red, green, blue }
}

fn parse_attribute<'a>(raw_attributes: &mut impl Iterator<Item = &'a str>) -> Option<u32> {
    raw_attributes.next()?.parse().ok()
}

fn parse_color<'a>(raw_attributes: &mut impl Iterator<Item = &'a str>) -> Option<Color> {
    match parse_attribute(raw_attributes)? {
        RsAnsiEscapeDecoder::ANSI_24_BIT_COLOR_FORMAT => parse_24_bit_color(raw_attributes),
        RsAnsiEscapeDecoder::ANSI_8_BIT_COLOR_FORMAT => parse_8_bit_color(raw_attributes),
        _ => None,
    }
}

fn parse_24_bit_color<'a>(raw_attributes: &mut impl Iterator<Item = &'a str>) -> Option<Color> {
    let red = parse_attribute(raw_attributes)?;
    let green = parse_attribute(raw_attributes)?;
    let blue = parse_attribute(raw_attributes)?;
    Some(color(red, green, blue))
}

fn parse_8_bit_color<'a>(raw_attributes: &mut impl Iterator<Item = &'a str>) -> Option<Color> {
    let attribute = parse_attribute(raw_attributes)?;
    match attribute {
        // Standard colors or high intensity colors
        0..=15 => Some(ANSI_4_BIT_COLORS[attribute as usize]),
        // 6 × 6 × 6 cube (216 colors): 16 + 36 × r + 6 × g + b (0 ≤ r, g, b ≤ 5)
        16..=231 => {
            let red = (attribute - 16) / 36 * 51;
            let green = (attribute - 16) % 36 / 6 * 51;
            let blue = (attribute - 16) % 6 * 51;
            Some(color(red, green, blue))
        }
        // Grayscale from black to white in 24 steps
        232..=255 => {
            let value = (attribute - 232) * 10 + 8;
            Some(color(value, value, value))
        }
        _ => None,
    }
}

/// The index of the nearest color of [`ANSI_4_BIT_COLORS`].
fn get_nearest_ansi_color(color: Color) -> usize {
    ANSI_4_BIT_COLORS
        .iter()
        .enumerate()
        .min_by_key(|(_, it)| calc_euclidean_distance(**it, color))
        .map_or(0, |(index, _)| index)
}

fn calc_euclidean_distance(from: Color, to: Color) -> u64 {
    let red_diff = f64::from(from.red) - f64::from(to.red);
    let green_diff = f64::from(from.green) - f64::from(to.green);
    let blue_diff = f64::from(from.blue) - f64::from(to.blue);
    (red_diff * red_diff + green_diff * green_diff + blue_diff * blue_diff)
        .sqrt()
        .round() as u64
}

fn get_color_attribute(
    real_ansi_color: usize,
    is_foreground: bool,
    is_under_dark_theme: bool,
) -> u32 {
    // Map the bright white foreground color to black on Windows under light themes, see
    // https://github.com/intellij-rust/intellij-rust/pull/3312#issue-249111003
    let is_forced_white_font_under_light_theme =
        real_ansi_color == BRIGHT_WHITE && is_foreground && cfg!(windows) && !is_under_dark_theme;
    let color_index = if is_forced_white_font_under_light_theme {
        BLACK
    } else {
        real_ansi_color
    } as u32;
    match (color_index, is_foreground) {
        (0..=7, true) => color_index + 30,
        (0..=7, false) => color_index + 40,
        (_, true) => color_index + 82,
        (_, false) => color_index + 92,
    }
}

const BLACK: usize = 0;
const BRIGHT_WHITE: usize = 15;

/// Black, red, green, yellow, blue, magenta, cyan and white, followed by their bright variants.
const ANSI_4_BIT_COLORS: [Color; 16] = [
    color(0, 0, 0),
    color(128, 0, 0),
    color(0, 128, 0),
    color(128, 128, 0),
    color(0, 0, 128),
    color(128, 0, 128),
    color(0, 128, 128),
    color(192, 192, 192),
    color(128, 128, 128),
    color(255, 0, 0),
    color(0, 255, 0),
    color(255, 255, 0),
    color(0, 0, 255),
    color(255, 0, 255),
    color(0, 255, 255),
    color(255, 255, 255),
];

#[cfg(test)]
mod tests {
    use super::*;

    const CSI: &str = RsAnsiEscapeDecoder::CSI;
    const COLOR_NAMES: [&str; 8] = [
        "BLACK", "RED", "GREEN", "YELLOW", "BLUE", "MAGENTA", "CYAN", "WHITE",
    ];

    fn make_24_bit_color_ctrl_seq(r: u32, g: u32, b: u32, is_foreground: bool) -> String {
        let kind = if is_foreground { "38;" } else { "48;" };
        format!("{CSI}0;{kind}2;{r};{g};{b}m")
    }

    fn make_8_bit_color_ctrl_seq(n: u32, is_foreground: bool) -> String {
        let kind = if is_foreground { "38;" } else { "48;" };
        format!("{CSI}0;{kind}5;{n}m")
    }

    /// The color expected for bright white text on the current platform.
    fn bright_white_fg() -> u32 {
        if cfg!(windows) { 0 } else { 15 }
    }

    fn check(raw_text: &str, expected: &[(String, String)]) {
        let mut decoder = RsAnsiEscapeDecoder::new(false);
        let mut actual = Vec::new();
        decoder.escape_text(
            raw_text,
            ProcessOutputType::Stdout,
            &mut |text, attributes| actual.push((text.to_owned(), attributes.escape_sequence())),
        );
        assert_eq!(actual, expected);
    }

    fn check_colors(inputs: &[(&str, String)], expected_indices: &[u32], is_foreground: bool) {
        let raw_text: String = inputs
            .iter()
            .map(|(name, seq)| format!("{seq}{name}"))
            .collect();
        let expected: Vec<_> = inputs
            .iter()
            .zip(expected_indices)
            .map(|((name, _), &index)| {
                (
                    name.to_string(),
                    make_8_bit_color_ctrl_seq(index, is_foreground),
                )
            })
            .collect();
        check(&raw_text, &expected);
    }

    fn standard_24_bit(is_foreground: bool) {
        let rgb = [
            (0, 0, 0),
            (129, 0, 0),
            (0, 129, 0),
            (129, 129, 0),
            (0, 0, 129),
            (129, 0, 129),
            (0, 129, 129),
            (193, 193, 193),
        ];
        let inputs: Vec<_> = COLOR_NAMES
            .iter()
            .zip(rgb)
            .map(|(name, (r, g, b))| (*name, make_24_bit_color_ctrl_seq(r, g, b, is_foreground)))
            .collect();
        check_colors(&inputs, &[0, 1, 2, 3, 4, 5, 6, 7], is_foreground);
    }

    fn bright_24_bit(is_foreground: bool) {
        let rgb = [
            (127, 127, 127),
            (254, 0, 0),
            (0, 254, 0),
            (254, 254, 0),
            (0, 0, 254),
            (254, 0, 254),
            (0, 254, 254),
            (254, 254, 254),
        ];
        let names: Vec<String> = COLOR_NAMES
            .iter()
            .map(|it| format!("BRIGHT {it}"))
            .collect();
        let inputs: Vec<_> = names
            .iter()
            .zip(rgb)
            .map(|(name, (r, g, b))| {
                (
                    name.as_str(),
                    make_24_bit_color_ctrl_seq(r, g, b, is_foreground),
                )
            })
            .collect();
        let white = if is_foreground { bright_white_fg() } else { 15 };
        check_colors(&inputs, &[8, 9, 10, 11, 12, 13, 14, white], is_foreground);
    }

    fn indexed_8_bit(indices: &[u32], is_foreground: bool) {
        let names: Vec<String> = COLOR_NAMES
            .iter()
            .map(|it| it.to_string())
            .chain(COLOR_NAMES.iter().map(|it| format!("BRIGHT {it}")))
            .collect();
        let inputs: Vec<_> = names
            .iter()
            .skip(if indices[0] == 8 { 8 } else { 0 })
            .zip(indices)
            .map(|(name, &n)| (name.as_str(), make_8_bit_color_ctrl_seq(n, is_foreground)))
            .collect();
        let mut expected: Vec<u32> = if indices[0] == 8 {
            (8..16).collect()
        } else {
            (0..indices.len() as u32).collect()
        };
        if is_foreground && *expected.last().unwrap() == 15 {
            *expected.last_mut().unwrap() = bright_white_fg();
        }
        check_colors(&inputs, &expected, is_foreground);
    }

    #[test]
    fn standard_24_bit_colors() {
        standard_24_bit(true);
        standard_24_bit(false);
    }

    #[test]
    fn bright_24_bit_colors() {
        bright_24_bit(true);
        bright_24_bit(false);
    }

    #[test]
    fn standard_8_bit_colors() {
        indexed_8_bit(&[0, 1, 2, 3, 4, 5, 6, 7], true);
        indexed_8_bit(&[0, 1, 2, 3, 4, 5, 6, 7], false);
    }

    #[test]
    fn bright_8_bit_colors() {
        indexed_8_bit(&[8, 9, 10, 11, 12, 13, 14, 15], true);
        indexed_8_bit(&[8, 9, 10, 11, 12, 13, 14, 15], false);
    }

    #[test]
    fn rgb_8_bit_colors() {
        let indices = [
            232, 88, 28, 142, 18, 90, 30, 250, 240, 196, 46, 226, 21, 201, 51, 255,
        ];
        indexed_8_bit(&indices, true);
        indexed_8_bit(&indices, false);
    }

    #[test]
    fn multiple_attributes() {
        check(
            &format!("{CSI}0m{CSI}48;2;0;0;0m{CSI}38;5;255mTEXT"),
            &[(
                "TEXT".to_owned(),
                format!("{CSI}0;48;5;0;38;5;{}m", bright_white_fg()),
            )],
        );
    }

    #[test]
    fn quantize() {
        assert_eq!(
            RsAnsiEscapeDecoder::quantize_ansi_colors(&format!("a{CSI}1;38;2;250;0;0mb"), true),
            format!("a{CSI}1;91mb")
        );
        assert_eq!(
            RsAnsiEscapeDecoder::quantize_ansi_colors(&format!("{CSI}38;7;1m{CSI}0m"), true),
            format!("{CSI}1m{CSI}0m")
        );
    }

    #[test]
    fn remove_escape_sequences() {
        let mut decoder = AnsiEscapeDecoder::default();
        assert_eq!(
            decoder.remove_escape_sequences(&format!(
                "{CSI}1m{CSI}32m   Compiling{CSI}0m foo v0.1.0{CSI}K"
            )),
            "   Compiling foo v0.1.0"
        );
    }
}
