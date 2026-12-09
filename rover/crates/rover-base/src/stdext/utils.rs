//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/Utils.kt

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use rustc_hash::{FxHashMap, FxHashSet};

pub trait UtilsPathExt {
    /// Applies `f` to the path and, if that yields nothing, to its canonical form with
    /// symlinks resolved.
    fn apply_with_symlink<T>(&self, f: impl FnMut(&Path) -> Option<T>) -> Option<T>;

    fn is_executable(&self) -> bool;
}

impl UtilsPathExt for Path {
    fn apply_with_symlink<T>(&self, mut f: impl FnMut(&Path) -> Option<T>) -> Option<T> {
        if let Some(result) = f(self) {
            return Some(result);
        }
        let canonical: PathBuf = std::fs::canonicalize(self).ok()?;
        f(&canonical)
    }

    #[cfg(unix)]
    fn is_executable(&self) -> bool {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(self).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }

    #[cfg(not(unix))]
    fn is_executable(&self) -> bool {
        self.exists()
    }
}

pub trait UtilsStrExt {
    /// The English plural of a word, following IntelliJ's `StringUtil.pluralize`.
    fn pluralize(&self) -> String;

    /// Upper-cases the first character, following IntelliJ's `StringUtil.capitalize`.
    fn capitalized(&self) -> String;
}

impl UtilsStrExt for str {
    fn pluralize(&self) -> String {
        if let Some(plural) = PLURALIZER.plural(self) {
            return plural;
        }
        let suffix = if self.ends_with('s') { "es" } else { "s" };
        restore_case(self, &format!("{self}{suffix}"))
    }

    fn capitalized(&self) -> String {
        let mut chars = self.chars();
        let Some(first) = chars.next() else {
            return String::new();
        };
        if chars.as_str().is_empty() {
            return self.to_uppercase();
        }
        if first.is_uppercase() {
            return self.to_owned();
        }
        format!("{}{}", to_upper(first), chars.as_str())
    }
}

pub trait UtilsI64Ext {
    fn is_power_of_two(&self) -> bool;
}

impl UtilsI64Ext for i64 {
    fn is_power_of_two(&self) -> bool {
        *self > 0 && *self & (*self - 1) == 0
    }
}

pub fn random_lowercase_alphabetic(length: usize) -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut state = RandomState::new().build_hasher().finish() | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ALPHABET[(state % ALPHABET.len() as u64) as usize] as char
        })
        .collect()
}

pub fn number_suffix(number: i32) -> &'static str {
    if (11..=13).contains(&(number % 100)) {
        return "th";
    }
    match number % 10 {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    }
}

fn to_upper(char: char) -> char {
    let mut upper = char.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(upper), None) => upper,
        _ => char,
    }
}

fn to_lower(char: char) -> char {
    let mut lower = char.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => char,
    }
}

/// Transfers the letter case of `word` onto `result`.
fn restore_case(word: &str, result: &str) -> String {
    if word == result {
        return result.to_owned();
    }
    let word: Vec<char> = word.chars().collect();
    let mut chars: Vec<char> = result.chars().collect();
    let len = chars.len().min(word.len());
    if len == 0 {
        return result.to_owned();
    }
    let mut i = 0;
    while i < len {
        let word_char = word[i];
        if chars[i] == word_char && i != len - 1 {
            i += 1;
            continue;
        }
        if word_char != to_lower(chars[i]) && word_char != to_upper(chars[i]) {
            break;
        }
        chars[i] = word_char;
        i += 1;
    }
    if i > 0 && i < chars.len() {
        let word_char = word[i - 1];
        let upper = to_upper(word_char);
        if upper != to_lower(word_char) {
            for char in &mut chars[i..] {
                *char = if word_char == upper {
                    to_upper(*char)
                } else {
                    to_lower(*char)
                };
            }
        }
    }
    chars.into_iter().collect()
}

static PLURALIZER: LazyLock<Pluralizer> = LazyLock::new(Pluralizer::new);

/// The pluralization half of IntelliJ's `Pluralizer`, a port of
/// <https://github.com/blakeembrey/pluralize>.
struct Pluralizer {
    irregular_singles: FxHashMap<&'static str, &'static str>,
    irregular_plurals: FxHashSet<&'static str>,
    uncountables: FxHashSet<&'static str>,
    plural_rules: Vec<(Regex, &'static str)>,
}

const IRREGULAR_RULES: &[(&str, &str)] = &[
    ("this", "these"),
    ("that", "those"),
    ("echo", "echoes"),
    ("dingo", "dingoes"),
    ("volcano", "volcanoes"),
    ("tornado", "tornadoes"),
    ("torpedo", "torpedoes"),
    ("genus", "genera"),
    ("viscus", "viscera"),
    ("stigma", "stigmata"),
    ("stoma", "stomata"),
    ("dogma", "dogmata"),
    ("lemma", "lemmata"),
    ("anathema", "anathemata"),
    ("ox", "oxen"),
    ("axe", "axes"),
    ("die", "dice"),
    ("yes", "yeses"),
    ("foot", "feet"),
    ("eave", "eaves"),
    ("goose", "geese"),
    ("tooth", "teeth"),
    ("quiz", "quizzes"),
    ("human", "humans"),
    ("proof", "proofs"),
    ("carve", "carves"),
    ("valve", "valves"),
    ("looey", "looies"),
    ("thief", "thieves"),
    ("groove", "grooves"),
    ("pickaxe", "pickaxes"),
    ("whiskey", "whiskies"),
];

/// Rules starting with `/` are unanchored regexes, the others must match the whole word.
const PLURAL_RULES: &[(&str, &str)] = &[
    ("/s?$", "s"),
    ("/([^aeiou]ese)$", "${1}"),
    ("/(ax|test)is$", "${1}es"),
    ("/(alias|[^aou]us|t[lm]as|gas|ris)$", "${1}es"),
    ("/(e[mn]u)s?$", "${1}s"),
    ("/([^l]ias|[aeiou]las|[ejzr]as|[iu]am)$", "${1}"),
    (
        "/(alumn|syllab|octop|vir|radi|nucle|fung|cact|stimul|termin|bacill|foc|uter|loc|strat)(?:us|i)$",
        "${1}i",
    ),
    ("/(alumn|alg|vertebr)(?:a|ae)$", "${1}ae"),
    ("/(seraph|cherub)(?:im)?$", "${1}im"),
    ("/(her|at|gr)o$", "${1}oes"),
    (
        "/(agend|addend|millenni|medi|dat|extrem|bacteri|desiderat|strat|candelabr|errat|ov|symposi|curricul|automat|quor)(?:a|um)$",
        "${1}a",
    ),
    (
        "/(apheli|hyperbat|periheli|asyndet|noumen|phenomen|criteri|organ|prolegomen|hedr|automat)(?:a|on)$",
        "${1}a",
    ),
    ("/sis$", "ses"),
    ("/(?:(kni|wi|li)fe|(ar|l|ea|eo|oa|hoo)f)$", "${1}${2}ves"),
    ("/([^aeiouy]|qu)y$", "${1}ies"),
    ("/([^ch][ieo][ln])ey$", "${1}ies"),
    ("/(x|ch|ss|sh|zz)$", "${1}es"),
    ("/(matr|cod|mur|sil|vert|ind|append)(?:ix|ex)$", "${1}ices"),
    ("(m|l)(?:ice|ouse)", "${1}ice"),
    ("/(pe)(?:rson|ople)$", "${1}ople"),
    ("/(child)(?:ren)?$", "${1}ren"),
    ("/eaux$", "${0}"),
    ("/m[ae]n$", "men"),
];

const UNCOUNTABLES: &[&str] = &[
    "adulthood",
    "advice",
    "agenda",
    "aid",
    "alcohol",
    "ammo",
    "anime",
    "athletics",
    "audio",
    "bison",
    "blood",
    "bream",
    "buffalo",
    "butter",
    "carp",
    "cash",
    "chassis",
    "chess",
    "clothing",
    "cod",
    "commerce",
    "cooperation",
    "corps",
    "debris",
    "diabetes",
    "digestion",
    "elk",
    "energy",
    "equipment",
    "excretion",
    "expertise",
    "flounder",
    "fun",
    "gallows",
    "garbage",
    "graffiti",
    "headquarters",
    "health",
    "herpes",
    "highjinks",
    "homework",
    "housework",
    "information",
    "jeans",
    "justice",
    "kudos",
    "labour",
    "literature",
    "machinery",
    "mackerel",
    "mail",
    "media",
    "mews",
    "moose",
    "music",
    "news",
    "pike",
    "plankton",
    "pliers",
    "police",
    "pollution",
    "premises",
    "rain",
    "research",
    "rice",
    "salmon",
    "scissors",
    "series",
    "sewage",
    "shambles",
    "shrimp",
    "species",
    "staff",
    "swine",
    "tennis",
    "traffic",
    "transportation",
    "trout",
    "tuna",
    "wealth",
    "welfare",
    "whiting",
    "wildebeest",
    "wildlife",
    "you",
    "/[^aeiou]ese$/i",
    "/deer$",
    "/fish$",
    "/measles$",
    "/o[iu]s$",
    "/pox$",
    "/sheep$",
];

impl Pluralizer {
    fn new() -> Pluralizer {
        let mut pluralizer = Pluralizer {
            irregular_singles: IRREGULAR_RULES.iter().copied().collect(),
            irregular_plurals: IRREGULAR_RULES.iter().map(|&(_, plural)| plural).collect(),
            uncountables: FxHashSet::default(),
            plural_rules: Vec::new(),
        };
        for &(rule, replacement) in PLURAL_RULES {
            pluralizer
                .plural_rules
                .push((sanitize_rule(rule), replacement));
        }
        for &word in UNCOUNTABLES {
            if word.starts_with('/') {
                pluralizer.plural_rules.push((sanitize_rule(word), "${0}"));
            } else {
                pluralizer.uncountables.insert(word);
            }
        }
        pluralizer
    }

    fn plural(&self, word: &str) -> Option<String> {
        let replaced = self.replace_word(word)?;
        Some(restore_case(word, &replaced))
    }

    fn replace_word(&self, word: &str) -> Option<String> {
        if word.is_empty() {
            return Some(String::new());
        }
        let lowercase = word.to_lowercase();
        if self.irregular_plurals.contains(lowercase.as_str()) {
            return Some(word.to_owned());
        }
        if let Some(replacement) = self.irregular_singles.get(lowercase.as_str()) {
            return Some((*replacement).to_owned());
        }
        if self.uncountables.contains(lowercase.as_str()) {
            return Some(word.to_owned());
        }
        self.plural_rules
            .iter()
            .rev()
            .find(|(rule, _)| rule.is_match(word))
            .map(|(rule, replacement)| rule.replace(word, *replacement).into_owned())
    }
}

fn sanitize_rule(rule: &str) -> Regex {
    let pattern = match rule.strip_prefix('/') {
        Some(pattern) => format!("(?i){pattern}"),
        None => format!("(?i)^{rule}$"),
    };
    Regex::new(&pattern).expect("pluralization rules are valid regexes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluralize() {
        let cases = [
            ("function", "functions"),
            ("struct", "structs"),
            ("type alias", "type aliases"),
            ("enum", "enums"),
            ("impl", "impls"),
            ("bench", "benches"),
            ("test", "tests"),
            ("macro", "macros"),
            ("static", "statics"),
            ("property", "properties"),
            ("Box", "Boxes"),
            ("knife", "knives"),
            ("child", "children"),
            ("mouse", "mice"),
            ("sheep", "sheep"),
            ("news", "news"),
            ("TOOTH", "TEETH"),
        ];
        for (word, plural) in cases {
            assert_eq!(word.pluralize(), plural, "plural of {word}");
        }
    }

    #[test]
    fn capitalized() {
        assert_eq!("".capitalized(), "");
        assert_eq!("a".capitalized(), "A");
        assert_eq!("test".capitalized(), "Test");
        assert_eq!("Test".capitalized(), "Test");
        assert_eq!("éa".capitalized(), "Éa");
    }

    #[test]
    fn misc() {
        assert_eq!(number_suffix(1), "st");
        assert_eq!(number_suffix(2), "nd");
        assert_eq!(number_suffix(3), "rd");
        assert_eq!(number_suffix(11), "th");
        assert_eq!(number_suffix(112), "th");
        assert_eq!(number_suffix(21), "st");
        assert!(8i64.is_power_of_two());
        assert!(!0i64.is_power_of_two());
        assert!(!(-8i64).is_power_of_two());
        let random = random_lowercase_alphabetic(8);
        assert_eq!(random.len(), 8);
        assert!(
            random
                .chars()
                .all(|char| char.is_ascii_digit() || char.is_ascii_lowercase())
        );
    }
}
