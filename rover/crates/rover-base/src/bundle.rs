//! Ported from intellij-rust: src/main/kotlin/org/rust/RsBundle.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/RsTomlBundle.kt

use std::borrow::Cow;
use std::sync::LazyLock;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

pub(crate) const BUNDLE: &str = "messages.RsBundle";
pub(crate) const TOML_BUNDLE: &str = "messages.RsTomlBundle";

pub const BUILTIN_ATTRIBUTES_JSON: &str =
    include_str!("../resources/compiler-info/builtin-attributes.json");
pub const COMPILER_FEATURES_JSON: &str =
    include_str!("../resources/compiler-info/compiler-features.json");

static RS_BUNDLE: LazyLock<ResourceBundle> = LazyLock::new(|| {
    ResourceBundle::new(
        BUNDLE,
        include_str!("../resources/messages/RsBundle.properties"),
    )
});

static RS_TOML_BUNDLE: LazyLock<ResourceBundle> = LazyLock::new(|| {
    ResourceBundle::new(
        TOML_BUNDLE,
        include_str!("../resources/messages/RsTomlBundle.properties"),
    )
});

pub struct RsBundle;

impl RsBundle {
    pub fn message(key: &str, params: &[&dyn MessageArg]) -> String {
        RS_BUNDLE.message(key, params)
    }

    pub fn contains_key(key: &str) -> bool {
        RS_BUNDLE.messages.contains_key(key)
    }
}

pub struct RsTomlBundle;

impl RsTomlBundle {
    pub fn message(key: &str, params: &[&dyn MessageArg]) -> String {
        RS_TOML_BUNDLE.message(key, params)
    }

    pub fn contains_key(key: &str) -> bool {
        RS_TOML_BUNDLE.messages.contains_key(key)
    }
}

/// A value substituted into a message pattern. Numbers are formatted like Java's
/// `NumberFormat` does, everything else verbatim.
#[derive(Debug, Clone, PartialEq)]
pub enum MessageArgValue<'a> {
    Text(Cow<'a, str>),
    Integer(i128),
    Float(f64),
}

pub trait MessageArg {
    fn message_arg(&self) -> MessageArgValue<'_>;
}

impl MessageArg for str {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Text(Cow::Borrowed(self))
    }
}

impl MessageArg for String {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Text(Cow::Borrowed(self))
    }
}

impl MessageArg for SmolStr {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Text(Cow::Borrowed(self))
    }
}

impl MessageArg for Cow<'_, str> {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Text(Cow::Borrowed(self))
    }
}

impl MessageArg for char {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Text(Cow::Owned(self.to_string()))
    }
}

impl MessageArg for bool {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Text(Cow::Borrowed(if *self { "true" } else { "false" }))
    }
}

impl<T: MessageArg + ?Sized> MessageArg for &T {
    fn message_arg(&self) -> MessageArgValue<'_> {
        (**self).message_arg()
    }
}

macro_rules! integer_message_args {
    ($($ty:ty),*) => {$(
        impl MessageArg for $ty {
            fn message_arg(&self) -> MessageArgValue<'_> {
                MessageArgValue::Integer(i128::from(*self))
            }
        }
    )*};
}

integer_message_args!(i8, i16, i32, i64, u8, u16, u32, u64);

impl MessageArg for usize {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Integer(*self as i128)
    }
}

impl MessageArg for isize {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Integer(*self as i128)
    }
}

impl MessageArg for f32 {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Float(f64::from(*self))
    }
}

impl MessageArg for f64 {
    fn message_arg(&self) -> MessageArgValue<'_> {
        MessageArgValue::Float(*self)
    }
}

/// The messages of one `.properties` file.
pub struct ResourceBundle {
    name: &'static str,
    messages: FxHashMap<String, String>,
}

impl ResourceBundle {
    pub fn new(name: &'static str, properties: &str) -> ResourceBundle {
        ResourceBundle {
            name,
            messages: parse_properties(properties).into_iter().collect(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.messages.get(key).map(String::as_str)
    }

    /// Looks up `key` and substitutes `params` the way IntelliJ's `AbstractBundle.message`
    /// does: the value is only treated as a `MessageFormat` pattern when there are parameters,
    /// and a missing key yields `!key!`.
    pub fn message(&self, key: &str, params: &[&dyn MessageArg]) -> String {
        let Some(value) = self.messages.get(key) else {
            tracing::error!("'{key}' is not found in {}", self.name);
            return format!("!{key}!");
        };
        if params.is_empty() || !value.contains('{') {
            return value.clone();
        }
        let args: Vec<MessageArgValue<'_>> =
            params.iter().map(|param| param.message_arg()).collect();
        format_message(value, &args)
            .unwrap_or_else(|InvalidFormat| format!("!invalid format: `{value}`!"))
    }
}

/// Parses the contents of a Java `.properties` file, following `java.util.Properties.load`.
pub(crate) fn parse_properties(text: &str) -> Vec<(String, String)> {
    let mut result = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim_start_matches(is_properties_whitespace);
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let mut logical = String::new();
        let mut current = line;
        loop {
            let trailing_backslashes = current.len() - current.trim_end_matches('\\').len();
            if trailing_backslashes % 2 == 0 {
                logical.push_str(current);
                break;
            }
            logical.push_str(&current[..current.len() - 1]);
            match lines.next() {
                Some(next) => current = next.trim_start_matches(is_properties_whitespace),
                None => break,
            }
        }
        result.push(split_property(&logical));
    }
    result
}

fn is_properties_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{c}')
}

fn split_property(line: &str) -> (String, String) {
    let mut key_end = line.len();
    let mut escaped = false;
    for (index, c) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '=' || c == ':' || is_properties_whitespace(c) {
            key_end = index;
            break;
        }
    }
    let key = &line[..key_end];
    let mut rest = line[key_end..].trim_start_matches(is_properties_whitespace);
    if let Some(stripped) = rest.strip_prefix(['=', ':']) {
        rest = stripped.trim_start_matches(is_properties_whitespace);
    }
    (unescape_property(key), unescape_property(rest))
}

fn unescape_property(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => result.push('\t'),
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('f') => result.push('\u{c}'),
            Some('u') => {
                let hex: String = chars.clone().take(4).collect();
                match u32::from_str_radix(&hex, 16)
                    .ok()
                    .filter(|_| hex.len() == 4)
                {
                    Some(code) => {
                        result.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                        for _ in 0..4 {
                            chars.next();
                        }
                    }
                    None => result.push('u'),
                }
            }
            Some(other) => result.push(other),
            None => {}
        }
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidFormat;

/// Formats `pattern` like `java.text.MessageFormat.format` in the English locale, supporting
/// plain, `number` and `choice` format elements.
pub fn format_message(
    pattern: &str,
    args: &[MessageArgValue<'_>],
) -> Result<String, InvalidFormat> {
    let mut result = String::new();
    for segment in parse_message_pattern(pattern)? {
        match segment {
            PatternSegment::Literal(text) => result.push_str(&text),
            PatternSegment::Argument { index, format } => {
                let Some(arg) = args.get(index) else {
                    result.push_str(&format!("{{{index}}}"));
                    continue;
                };
                match format {
                    ElementFormat::Plain => match arg {
                        MessageArgValue::Text(text) => result.push_str(text),
                        number => result.push_str(&format_number(number, NumberStyle::Default)?),
                    },
                    ElementFormat::Number(style) => result.push_str(&format_number(arg, style)?),
                    ElementFormat::Choice(choice) => {
                        let number = match arg {
                            MessageArgValue::Integer(value) => *value as f64,
                            MessageArgValue::Float(value) => *value,
                            MessageArgValue::Text(_) => return Err(InvalidFormat),
                        };
                        let chosen = choice.format(number);
                        if chosen.contains('{') {
                            result.push_str(&format_message(chosen, args)?);
                        } else {
                            result.push_str(chosen);
                        }
                    }
                }
            }
        }
    }
    Ok(result)
}

enum PatternSegment {
    Literal(String),
    Argument { index: usize, format: ElementFormat },
}

enum ElementFormat {
    Plain,
    Number(NumberStyle),
    Choice(ChoiceFormat),
}

#[derive(Clone, Copy)]
enum NumberStyle {
    Default,
    Integer,
    Percent,
}

fn parse_message_pattern(pattern: &str) -> Result<Vec<PatternSegment>, InvalidFormat> {
    #[derive(PartialEq)]
    enum Part {
        Raw,
        Index,
        Type,
        Modifier,
    }

    let mut segments = Vec::new();
    let mut raw = String::new();
    let (mut index, mut type_, mut modifier) = (String::new(), String::new(), String::new());
    let mut part = Part::Raw;
    let mut in_quote = false;
    let mut brace_depth = 0usize;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if part == Part::Raw {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    raw.push('\'');
                    chars.next();
                } else {
                    in_quote = !in_quote;
                }
            } else if c == '{' && !in_quote {
                part = Part::Index;
            } else {
                raw.push(c);
            }
            continue;
        }
        let segment = match part {
            Part::Index => &mut index,
            Part::Type => &mut type_,
            Part::Modifier | Part::Raw => &mut modifier,
        };
        if in_quote {
            segment.push(c);
            if c == '\'' {
                in_quote = false;
            }
            continue;
        }
        match c {
            ',' if part != Part::Modifier => {
                part = if part == Part::Index {
                    Part::Type
                } else {
                    Part::Modifier
                };
            }
            '{' => {
                brace_depth += 1;
                segment.push(c);
            }
            '}' if brace_depth == 0 => {
                if !raw.is_empty() {
                    segments.push(PatternSegment::Literal(std::mem::take(&mut raw)));
                }
                segments.push(make_argument(&index, &type_, &modifier)?);
                index.clear();
                type_.clear();
                modifier.clear();
                part = Part::Raw;
            }
            '}' => {
                brace_depth -= 1;
                segment.push(c);
            }
            ' ' if part == Part::Type && segment.is_empty() => {}
            '\'' => {
                in_quote = true;
                segment.push(c);
            }
            _ => segment.push(c),
        }
    }
    if part != Part::Raw {
        return Err(InvalidFormat);
    }
    if !raw.is_empty() {
        segments.push(PatternSegment::Literal(raw));
    }
    Ok(segments)
}

fn make_argument(
    index: &str,
    type_: &str,
    modifier: &str,
) -> Result<PatternSegment, InvalidFormat> {
    let index = index.parse::<usize>().map_err(|_| InvalidFormat)?;
    let format = match type_.trim().to_ascii_lowercase().as_str() {
        "" => ElementFormat::Plain,
        "number" => ElementFormat::Number(match modifier.trim().to_ascii_lowercase().as_str() {
            "" => NumberStyle::Default,
            "integer" => NumberStyle::Integer,
            "percent" => NumberStyle::Percent,
            _ => {
                tracing::warn!("unsupported number format `{modifier}`");
                return Err(InvalidFormat);
            }
        }),
        "choice" => ElementFormat::Choice(ChoiceFormat::parse(modifier)?),
        _ => {
            tracing::warn!("unsupported message format type `{type_}`");
            return Err(InvalidFormat);
        }
    };
    Ok(PatternSegment::Argument { index, format })
}

/// `java.text.ChoiceFormat`: picks the format of the greatest limit not exceeding the number.
struct ChoiceFormat {
    limits: Vec<f64>,
    formats: Vec<String>,
}

impl ChoiceFormat {
    fn parse(pattern: &str) -> Result<ChoiceFormat, InvalidFormat> {
        let mut limits = Vec::new();
        let mut formats = Vec::new();
        let mut limit_text = String::new();
        let mut format_text = String::new();
        let mut in_limit = true;
        let mut in_quote = false;
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            let segment = if in_limit {
                &mut limit_text
            } else {
                &mut format_text
            };
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    segment.push('\'');
                    chars.next();
                } else {
                    in_quote = !in_quote;
                }
            } else if in_quote {
                segment.push(c);
            } else if in_limit && matches!(c, '<' | '#' | '\u{2264}') {
                let mut limit = parse_choice_limit(&limit_text)?;
                if c == '<' && limit.is_finite() {
                    limit = next_up(limit);
                }
                if limits.last().is_some_and(|&last| limit <= last) {
                    return Err(InvalidFormat);
                }
                limits.push(limit);
                limit_text.clear();
                in_limit = false;
            } else if !in_limit && c == '|' {
                formats.push(std::mem::take(&mut format_text));
                in_limit = true;
            } else {
                segment.push(c);
            }
        }
        if !in_limit {
            formats.push(format_text);
        }
        if limits.len() != formats.len() {
            return Err(InvalidFormat);
        }
        Ok(ChoiceFormat { limits, formats })
    }

    fn format(&self, number: f64) -> &str {
        let index = self
            .limits
            .iter()
            .take_while(|&&limit| number >= limit)
            .count()
            .saturating_sub(1);
        self.formats.get(index).map_or("", String::as_str)
    }
}

fn parse_choice_limit(text: &str) -> Result<f64, InvalidFormat> {
    match text.trim() {
        "\u{221E}" => Ok(f64::INFINITY),
        "-\u{221E}" => Ok(f64::NEG_INFINITY),
        "" => Err(InvalidFormat),
        number => number.parse().map_err(|_| InvalidFormat),
    }
}

fn next_up(value: f64) -> f64 {
    if value == 0.0 {
        return f64::from_bits(1);
    }
    let bits = value.to_bits();
    f64::from_bits(if value > 0.0 { bits + 1 } else { bits - 1 })
}

/// Formats a number like Java's English `NumberFormat` (`#,##0.###`, `#,##0`, `#,##0%`) with
/// half-even rounding.
fn format_number(arg: &MessageArgValue<'_>, style: NumberStyle) -> Result<String, InvalidFormat> {
    let value = match *arg {
        MessageArgValue::Integer(value) => {
            return Ok(match style {
                NumberStyle::Default | NumberStyle::Integer => group_digits(&value.to_string()),
                NumberStyle::Percent => format!("{}%", group_digits(&(value * 100).to_string())),
            });
        }
        MessageArgValue::Float(value) => value,
        MessageArgValue::Text(_) => return Err(InvalidFormat),
    };
    if value.is_nan() {
        return Ok("\u{FFFD}".to_owned());
    }
    let (value, fraction_digits, suffix) = match style {
        NumberStyle::Default => (value, 3, ""),
        NumberStyle::Integer => (value, 0, ""),
        NumberStyle::Percent => (value * 100.0, 0, "%"),
    };
    if value.is_infinite() {
        let sign = if value < 0.0 { "-" } else { "" };
        return Ok(format!("{sign}\u{221E}{suffix}"));
    }
    let formatted = format!("{value:.fraction_digits$}");
    let (integer, fraction) = formatted.split_once('.').unwrap_or((&formatted, ""));
    let fraction = fraction.trim_end_matches('0');
    let mut result = group_digits(integer);
    if !fraction.is_empty() {
        result.push('.');
        result.push_str(fraction);
    }
    result.push_str(suffix);
    Ok(result)
}

fn group_digits(integer: &str) -> String {
    let (sign, digits) = match integer.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", integer),
    };
    let mut result = String::with_capacity(integer.len() + digits.len() / 3);
    result.push_str(sign);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(pattern: &str, args: &[&dyn MessageArg]) -> String {
        let args: Vec<_> = args.iter().map(|arg| arg.message_arg()).collect();
        format_message(pattern, &args).unwrap()
    }

    #[test]
    fn parses_properties() {
        let properties = parse_properties(
            "# comment\n  ! another comment\n\nkey=value\nspaced : value with spaces  \n\
             continued=first \\\n    second\nescaped\\=key=a\\tb\\u0041\\\\\nempty\nkey\\ with\\ space value\n\
             lead=\\ leading\n",
        );
        assert_eq!(
            properties,
            [
                ("key", "value"),
                ("spaced", "value with spaces  "),
                ("continued", "first second"),
                ("escaped=key", "a\tbA\\"),
                ("empty", ""),
                ("key with space", "value"),
                ("lead", " leading"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
        );
    }

    #[test]
    fn rs_bundle_messages() {
        assert_eq!(RsBundle::message("label.rust.files", &[]), "Rust files");
        assert_eq!(RsBundle::message("and.impls", &[]), " and impls");
        assert_eq!(
            RsBundle::message("action.rerun.text", &[&"test foo"]),
            "Rerun 'test foo'"
        );
        assert_eq!(
            RsBundle::message(
                "macro.expansion.error.MemExpParsingError.message",
                &[&"x + ", &"expr"]
            ),
            "can't parse `x + ` as `expr`"
        );
        assert_eq!(
            RsBundle::message("inspection.message.condition.always", &[&true]),
            "Condition is always ''true''"
        );
        assert_eq!(
            RsBundle::message("settings.rust.toolchain.invalid.toolchain.error", &[]),
            "Invalid toolchain location: can''t find Cargo in {0}"
        );
        assert_eq!(RsBundle::message("no.such.key", &[]), "!no.such.key!");
        assert!(RsBundle::contains_key("label.rust.files"));
        assert_eq!(
            RsTomlBundle::message("inspection.duplicated.key.problem", &[]),
            "Property redefinition is not allowed"
        );
    }

    #[test]
    fn choice_messages() {
        let usages = |count: i32| RsBundle::message("rust.code.vision.usage.hint", &[&count]);
        assert_eq!(usages(0), "no usages");
        assert_eq!(usages(1), "1 usage");
        assert_eq!(usages(1234), "1,234 usages");
        assert_eq!(usages(-1), "no usages");
        assert_eq!(
            RsBundle::message(
                "notification.content.choice.with",
                &[&"Done", &"warnings", &1]
            ),
            "Done with warnings"
        );
        assert_eq!(
            RsBundle::message(
                "notification.content.choice.with",
                &[&"Done", &"warnings", &0]
            ),
            "Done"
        );
        assert_eq!(
            RsBundle::message("rust.code.vision.usage.hint", &[&"many"]),
            "!invalid format: `{0,choice, 0#no usages|1#1 usage|2#{0,number} usages}`!"
        );
    }

    #[test]
    fn message_format() {
        assert_eq!(format("{0} and {1}", &[&"a", &"b"]), "a and b");
        assert_eq!(format("{1}{0}{2}", &[&"a", &"b"]), "ba{2}");
        assert_eq!(format("'{0}' is {0}", &[&"x"]), "{0} is x");
        assert_eq!(format("it''s '{'{0}'}'", &[&"x"]), "it's {x}");
        assert_eq!(format("{0}", &[&1234567]), "1,234,567");
        assert_eq!(format("{0}", &[&-1234]), "-1,234");
        assert_eq!(format("{0}", &[&1.23456]), "1.235");
        assert_eq!(format("{0}", &[&2.5_f64]), "2.5");
        assert_eq!(format("{0,number,integer}", &[&2.5_f64]), "2");
        assert_eq!(format("{0,number,integer}", &[&3.5_f64]), "4");
        assert_eq!(format("{0, number, percent}", &[&0.25_f64]), "25%");
        assert_eq!(format("{0,choice,0#none|1<many: '{'0'}'}", &[&1]), "none");
        assert_eq!(
            format("{0,choice,0#none|1<many: '{'0'}'}", &[&2]),
            "many: 2"
        );
        assert_eq!(format("{0,choice,0#it''s|1#x}", &[&0]), "it's");
        assert!(format_message("{0", &[]).is_err());
        assert!(format_message("{x}", &[]).is_err());
        assert!(format_message("{0,date}", &[MessageArgValue::Integer(0)]).is_err());
    }

    #[test]
    fn compiler_info_json() {
        let attributes: serde_json::Value = serde_json::from_str(BUILTIN_ATTRIBUTES_JSON).unwrap();
        let attributes = attributes.as_array().unwrap();
        let allow = attributes.iter().find(|it| it["name"] == "allow").unwrap();
        assert_eq!(allow["type"], "Normal");
        assert_eq!(allow["duplicates"], "DuplicatesOk");
        assert_eq!(allow["gated"], false);
        assert!(allow["template"]["list"].is_string());

        let features: serde_json::Value = serde_json::from_str(COMPILER_FEATURES_JSON).unwrap();
        let features = features.as_array().unwrap();
        assert!(features.len() > 100);
        assert!(
            features
                .iter()
                .all(|it| it["name"].is_string() && it["state"].is_string())
        );
        let abi_sysv64 = features
            .iter()
            .find(|it| it["name"] == "abi_sysv64")
            .unwrap();
        assert_eq!(abi_sysv64["state"], "accepted");
        assert_eq!(abi_sysv64["since"], "1.24.0");
    }
}
