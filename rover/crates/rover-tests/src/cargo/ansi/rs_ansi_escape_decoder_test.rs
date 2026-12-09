//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/RsAnsiEscapeDecoderTest.kt

use rover_base::openapiext::ProcessOutputType;
use rover_cargo::util::ansi::RsAnsiEscapeDecoder;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

const CSI: &str = RsAnsiEscapeDecoder::CSI;
const ANSI_24_BIT_COLOR_FORMAT: u32 = RsAnsiEscapeDecoder::ANSI_24_BIT_COLOR_FORMAT;
const ANSI_8_BIT_COLOR_FORMAT: u32 = RsAnsiEscapeDecoder::ANSI_8_BIT_COLOR_FORMAT;

const STANDARD: [&str; 8] = [
    "BLACK", "RED", "GREEN", "YELLOW", "BLUE", "MAGENTA", "CYAN", "WHITE",
];
const BRIGHT: [&str; 8] = [
    "BRIGHT BLACK",
    "BRIGHT RED",
    "BRIGHT GREEN",
    "BRIGHT YELLOW",
    "BRIGHT BLUE",
    "BRIGHT MAGENTA",
    "BRIGHT CYAN",
    "BRIGHT WHITE",
];

/// The raw text of a test and the colored chunks expected from it.
struct ColoredText {
    raw_text: String,
    output_type: ProcessOutputType,
    expected_colored_chunks: Vec<(String, String)>,
}

impl ColoredText {
    fn new(raw_text: String) -> ColoredText {
        ColoredText {
            raw_text,
            output_type: ProcessOutputType::Stdout,
            expected_colored_chunks: Vec::new(),
        }
    }

    fn add_expected(mut self, text: &str, color_key: String) -> ColoredText {
        self.expected_colored_chunks
            .push((text.to_owned(), color_key));
        self
    }
}

fn check(text: ColoredText) {
    let mut decoder = RsAnsiEscapeDecoder::default();
    let mut actual_colored_chunks = Vec::new();
    decoder.escape_text(&text.raw_text, text.output_type, &mut |s, attrs| {
        actual_colored_chunks.push((s.to_owned(), attrs.escape_sequence()))
    });
    assert_eq!(text.expected_colored_chunks, actual_colored_chunks);
}

fn make_24_bit_color_ctrl_seq(r: u32, g: u32, b: u32, is_foreground: bool) -> String {
    let kind = if is_foreground { "38;" } else { "48;" };
    format!("{CSI}0;{kind}{ANSI_24_BIT_COLOR_FORMAT};{r};{g};{b}m")
}

fn make_8_bit_color_ctrl_seq(n: u32, is_foreground: bool) -> String {
    let kind = if is_foreground { "38;" } else { "48;" };
    format!("{CSI}0;{kind}{ANSI_8_BIT_COLOR_FORMAT};{n}m")
}

/// The raw text coloring each name with its control sequence.
fn colored(names: &[&str], sequences: impl IntoIterator<Item = String>) -> ColoredText {
    ColoredText::new(
        names
            .iter()
            .zip(sequences)
            .map(|(name, seq)| format!("{seq}{name}"))
            .collect(),
    )
}

fn expect_8_bit(
    mut text: ColoredText,
    names: &[&str],
    indices: impl IntoIterator<Item = u32>,
    is_foreground: bool,
) -> ColoredText {
    for (name, n) in names.iter().zip(indices) {
        text = text.add_expected(name, make_8_bit_color_ctrl_seq(n, is_foreground));
    }
    text
}

const STANDARD_24_BIT: [(u32, u32, u32); 8] = [
    (0, 0, 0),
    (129, 0, 0),
    (0, 129, 0),
    (129, 129, 0),
    (0, 0, 129),
    (129, 0, 129),
    (0, 129, 129),
    (193, 193, 193),
];

const BRIGHT_24_BIT: [(u32, u32, u32); 8] = [
    (127, 127, 127),
    (254, 0, 0),
    (0, 254, 0),
    (254, 254, 0),
    (0, 0, 254),
    (254, 0, 254),
    (0, 254, 254),
    (254, 254, 254),
];

/// `BRIGHT WHITE` in the foreground is quantized to black on Windows.
fn bright_white(is_foreground: bool) -> u32 {
    if is_foreground && cfg!(windows) {
        0
    } else {
        15
    }
}

fn check_24_bit(colors: [(u32, u32, u32); 8], names: [&str; 8], first: u32, is_foreground: bool) {
    let text = colored(
        &names,
        colors
            .iter()
            .map(|&(r, g, b)| make_24_bit_color_ctrl_seq(r, g, b, is_foreground)),
    );
    let mut indices: Vec<u32> = (first..first + 8).collect();
    if first == 8 {
        indices[7] = bright_white(is_foreground);
    }
    check(expect_8_bit(text, &names, indices, is_foreground));
}

fn check_8_bit(names: [&str; 8], first: u32, is_foreground: bool) {
    let text = colored(
        &names,
        (first..first + 8).map(|n| make_8_bit_color_ctrl_seq(n, is_foreground)),
    );
    let mut indices: Vec<u32> = (first..first + 8).collect();
    if first == 8 {
        indices[7] = bright_white(is_foreground);
    }
    check(expect_8_bit(text, &names, indices, is_foreground));
}

fn check_rgb_8_bit(is_foreground: bool) {
    let names: Vec<&str> = STANDARD.iter().chain(&BRIGHT).copied().collect();
    let text = colored(
        &names,
        [
            232, 88, 28, 142, 18, 90, 30, 250, 240, 196, 46, 226, 21, 201, 51, 255,
        ]
        .map(|n| make_8_bit_color_ctrl_seq(n, is_foreground)),
    );
    let mut indices: Vec<u32> = (0..16).collect();
    indices[15] = bright_white(is_foreground);
    check(expect_8_bit(text, &names, indices, is_foreground));
}

fn test_standard_24_bit_colors_foreground(_: &MethodContext<'_>) {
    check_24_bit(STANDARD_24_BIT, STANDARD, 0, true);
}

fn test_standard_24_bit_colors_background(_: &MethodContext<'_>) {
    check_24_bit(STANDARD_24_BIT, STANDARD, 0, false);
}

fn test_bright_24_bit_colors_foreground(_: &MethodContext<'_>) {
    check_24_bit(BRIGHT_24_BIT, BRIGHT, 8, true);
}

fn test_bright_24_bit_colors_background(_: &MethodContext<'_>) {
    check_24_bit(BRIGHT_24_BIT, BRIGHT, 8, false);
}

fn test_standard_8_bit_colors_foreground(_: &MethodContext<'_>) {
    check_8_bit(STANDARD, 0, true);
}

fn test_standard_8_bit_colors_background(_: &MethodContext<'_>) {
    check_8_bit(STANDARD, 0, false);
}

fn test_bright_8_bit_colors_foreground(_: &MethodContext<'_>) {
    check_8_bit(BRIGHT, 8, true);
}

fn test_bright_8_bit_colors_background(_: &MethodContext<'_>) {
    check_8_bit(BRIGHT, 8, false);
}

fn test_rgb_8_bit_colors_foreground(_: &MethodContext<'_>) {
    check_rgb_8_bit(true);
}

fn test_rgb_8_bit_colors_background(_: &MethodContext<'_>) {
    check_rgb_8_bit(false);
}

fn test_multiple_attributes(_: &MethodContext<'_>) {
    check(
        ColoredText::new(format!(
            "{CSI}0m{CSI}48;{ANSI_24_BIT_COLOR_FORMAT};0;0;0m{CSI}38;{ANSI_8_BIT_COLOR_FORMAT};255mTEXT"
        ))
        .add_expected(
            "TEXT",
            format!(
                "{CSI}0;48;{ANSI_8_BIT_COLOR_FORMAT};0;38;{ANSI_8_BIT_COLOR_FORMAT};{}m",
                bright_white(true)
            ),
        ),
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsAnsiEscapeDecoderTest",
        [
            test_standard_24_bit_colors_foreground,
            test_standard_24_bit_colors_background,
            test_bright_24_bit_colors_foreground,
            test_bright_24_bit_colors_background,
            test_standard_8_bit_colors_foreground,
            test_standard_8_bit_colors_background,
            test_bright_8_bit_colors_foreground,
            test_bright_8_bit_colors_background,
            test_rgb_8_bit_colors_foreground,
            test_rgb_8_bit_colors_background,
            test_multiple_attributes
        ]
    );
}
