//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/macros/RsCollectionElementNameMacro.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_syntax::names_validator::RsNamesValidator;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::framework::completion::LookupElement;
use crate::template::macros::{Expression, ExpressionContext, Macro, TextResult};

const SUFFIXES: [&str; 2] = ["_list", "_set"];

/// Suggests the name of an element of the collection expression passed as the only parameter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsCollectionElementNameMacro;

impl Macro for RsCollectionElementNameMacro {
    fn name(&self) -> &str {
        "rustCollectionElementName"
    }

    fn presentable_name(&self) -> &str {
        "rustCollectionElementName()"
    }

    fn calculate_result_with_quick(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
        _quick: bool,
    ) -> Option<TextResult> {
        let param = get_collection_expr_str(params, context)?;
        let mut param = param.as_str();
        param = param.strip_suffix(".iter()").unwrap_or(param);
        param = param.strip_suffix(".iter_mut()").unwrap_or(param);
        param = param.strip_suffix(".into_iter()").unwrap_or(param);

        if let Some(last_dot) = param.rfind('.') {
            param = &param[last_dot + 1..];
        }
        if let Some(last_double_colon) = param.rfind("::").filter(|&it| it > 0) {
            param = &param[..last_double_colon];
        }
        if param.ends_with(')')
            && let Some(last_paren) = param.rfind('(').filter(|&it| it > 0)
        {
            param = &param[..last_paren];
        }

        let name = unpluralize(param)?;
        RsNamesValidator::is_identifier(&name).then_some(TextResult(name))
    }

    fn calculate_lookup_items(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
    ) -> Option<Vec<LookupElement>> {
        let result = self.calculate_result(params, context)?.to_string();
        let words: Vec<&str> = result.split('_').collect();
        if words.len() <= 1 {
            return None;
        }
        Some(
            (0..words.len())
                .map(|i| LookupElement::create(words[i..].join("_")))
                .collect(),
        )
    }
}

fn get_collection_expr_str(
    params: &[&dyn Expression],
    context: &dyn ExpressionContext,
) -> Option<String> {
    match params {
        [param] => param.calculate_result(context).map(|it| it.to_string()),
        _ => None,
    }
}

fn unpluralize(name: &str) -> Option<String> {
    for suffix in SUFFIXES {
        if let Some(stem) = name.strip_suffix(suffix) {
            return Some(stem.to_owned());
        }
    }
    string_util_unpluralize(name)
}

/// IntelliJ's `StringUtil.unpluralize`.
fn string_util_unpluralize(word: &str) -> Option<String> {
    if let Some(singular) = SINGULARIZER.singular(word) {
        return Some(singular);
    }
    let trimmed = word.strip_suffix("es").or_else(|| word.strip_suffix('s'))?;
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

static SINGULARIZER: LazyLock<Singularizer> = LazyLock::new(Singularizer::new);

/// The singularization half of IntelliJ's `Pluralizer`, a port of
/// <https://github.com/blakeembrey/pluralize>.
struct Singularizer {
    irregular_plurals: FxHashMap<&'static str, &'static str>,
    irregular_singles: FxHashSet<&'static str>,
    uncountables: FxHashSet<&'static str>,
    singular_rules: Vec<(Regex, &'static str)>,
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
const SINGULAR_RULES: &[(&str, &str)] = &[
    ("/(.)s$", "${1}"),
    ("/([^aeiou]s)es$", "${1}"),
    (
        r"/(wi|kni|(?:after|half|high|low|mid|non|night|[^\w]|^)li)ves$",
        "${1}fe",
    ),
    ("/(ar|(?:wo|[ae])l|[eo][ao])ves$", "${1}f"),
    ("/ies$", "y"),
    (
        r"/\b([pl]|zomb|(?:neck|cross)?t|coll|faer|food|gen|goon|group|lass|talk|goal|cut)ies$",
        "${1}ie",
    ),
    (r"/\b(mon|smil)ies$", "${1}ey"),
    ("(m|l)ice", "${1}ouse"),
    ("/(seraph|cherub)im$", "${1}"),
    (
        "/.(x|ch|ss|sh|zz|tto|go|cho|alias|[^aou]us|t[lm]as|gas|(?:her|at|gr)o|ris)(?:es)?$",
        "${1}",
    ),
    (
        "/(analy|^ba|diagno|parenthe|progno|synop|the|empha|cri)(?:sis|ses)$",
        "${1}sis",
    ),
    ("/(movie|twelve|abuse|e[mn]u)s$", "${1}"),
    ("/(test)(?:is|es)$", "${1}is"),
    (
        "/(x|ch|.ss|sh|zz|tto|go|cho|alias|[^aou]us|tlas|gas|(?:her|at|gr)o|ris)(?:es)?$",
        "${1}",
    ),
    ("/(e[mn]u)s?$", "${1}"),
    ("/(cookie|movie|twelve)s$", "${1}"),
    ("/(cris|test|diagnos)(?:is|es)$", "${1}is"),
    (
        "/(alumn|syllab|octop|vir|radi|nucle|fung|cact|stimul|termin|bacill|foc|uter|loc|strat)(?:us|i)$",
        "${1}us",
    ),
    (
        "/(agend|addend|millenni|dat|extrem|bacteri|desiderat|strat|candelabr|errat|ov|symposi|curricul|quor)a$",
        "${1}um",
    ),
    (
        "/(apheli|hyperbat|periheli|asyndet|noumen|phenomen|criteri|organ|prolegomen|hedr|automat)a$",
        "${1}on",
    ),
    ("/(alumn|alg|vertebr)ae$", "${1}a"),
    ("/(cod|mur|sil|vert|ind)ices$", "${1}ex"),
    ("/(matr|append)ices$", "${1}ix"),
    ("/(pe)(rson|ople)$", "${1}rson"),
    ("/(child)ren$", "${1}"),
    ("/(eau)x?$", "${1}"),
    ("/men$", "man"),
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

impl Singularizer {
    fn new() -> Singularizer {
        let mut singularizer = Singularizer {
            irregular_plurals: IRREGULAR_RULES
                .iter()
                .map(|&(single, plural)| (plural, single))
                .collect(),
            irregular_singles: IRREGULAR_RULES.iter().map(|&(single, _)| single).collect(),
            uncountables: FxHashSet::default(),
            singular_rules: Vec::new(),
        };
        for &(rule, replacement) in SINGULAR_RULES {
            singularizer
                .singular_rules
                .push((sanitize_rule(rule), replacement));
        }
        for &word in UNCOUNTABLES {
            if word.starts_with('/') {
                singularizer
                    .singular_rules
                    .push((sanitize_rule(word), "${0}"));
            } else {
                singularizer.uncountables.insert(word);
            }
        }
        singularizer
    }

    fn singular(&self, word: &str) -> Option<String> {
        let replaced = self.replace_word(word)?;
        Some(restore_case(word, &replaced))
    }

    fn replace_word(&self, word: &str) -> Option<String> {
        if word.is_empty() {
            return Some(String::new());
        }
        let lowercase = word.to_lowercase();
        if self.irregular_singles.contains(lowercase.as_str()) {
            return Some(word.to_owned());
        }
        if let Some(replacement) = self.irregular_plurals.get(lowercase.as_str()) {
            return Some((*replacement).to_owned());
        }
        if self.uncountables.contains(lowercase.as_str()) {
            return Some(word.to_owned());
        }
        self.singular_rules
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
    Regex::new(&pattern).expect("singularization rules are valid regexes")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpluralize_words() {
        let cases = [
            ("pluralses", Some("plurals")),
            ("Inheritses", Some("Inherits")),
            ("ss", Some("s")),
            ("Is", Some("I")),
            ("s", None),
            ("zs", Some("z")),
            ("cases", Some("case")),
            ("Indices", Some("Index")),
            ("fixes", Some("fix")),
            ("men", Some("man")),
            ("leaves", Some("leaf")),
            ("cookies", Some("cookie")),
            ("searches", Some("search")),
            ("process", Some("process")),
            ("PROPERTIES", Some("PROPERTY")),
            ("THESE", Some("THIS")),
            ("databases", Some("database")),
            ("bases", Some("basis")),
            ("items", Some("item")),
            ("item_list", Some("item")),
            ("foo", None),
        ];
        for (word, expected) in cases {
            assert_eq!(
                unpluralize(word).as_deref(),
                expected,
                "unpluralize({word})"
            );
        }
    }
}
