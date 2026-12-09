/// Rust keywords (strict, reserved and edition-dependent) that cannot be used as identifiers.
const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Appends `_` to identifiers colliding with Rust keywords (`CONVENTIONS.md` §2.10).
pub fn escape_keyword(name: String) -> String {
    if RUST_KEYWORDS.contains(&name.as_str()) {
        name + "_"
    } else {
        name
    }
}

/// Splits a grammar name into words the way Grammar-Kit does for element type constants:
/// `StructItem` -> `Struct Item`, `Macro2` -> `Macro 2`, `CompactTT` -> `Compact TT`.
fn words(name: &str, split_digits: bool) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    for (index, &char) in chars.iter().enumerate() {
        if char == '_' {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        if let Some(&previous) = index.checked_sub(1).and_then(|index| chars.get(index)) {
            let next = chars.get(index + 1).copied();
            let boundary = if char.is_ascii_uppercase() {
                previous.is_ascii_lowercase()
                    || previous.is_ascii_digit()
                    || previous.is_ascii_uppercase() && next.is_some_and(|c| c.is_ascii_lowercase())
            } else if char.is_ascii_digit() {
                split_digits && !previous.is_ascii_digit()
            } else {
                split_digits && previous.is_ascii_digit()
            };
            if boundary && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        }
        current.push(char);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// The `SyntaxKind` variant name of a rule or token, Grammar-Kit's element type constant name.
pub fn kind_name(name: &str) -> String {
    words(name, true).join("_").to_ascii_uppercase()
}

/// The snake case form of a grammar name, without keyword escaping. Digits stay attached to the
/// preceding word (`Macro2` -> `macro2`) so that generated sub-function suffixes (`Macro_2`)
/// never collide with rule names.
pub fn snake(name: &str) -> String {
    let mut result = words(name, false).join("_").to_ascii_lowercase();
    if name.ends_with('_') {
        result.push('_');
    }
    result
}

/// A Rust function or method name for a grammar name.
pub fn fn_name(name: &str) -> String {
    escape_keyword(snake(name))
}

/// Converts a Java `SCREAMING_SNAKE` constant to a Rust `UpperCamelCase` enum variant.
pub fn upper_camel(name: &str) -> String {
    name.split('_')
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    first.to_ascii_uppercase().to_string() + &chars.as_str().to_ascii_lowercase()
                }
                None => String::new(),
            }
        })
        .collect()
}

/// The last segment of a qualified Java class name, without generic arguments.
pub fn simple_class_name(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit('.').next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_names() {
        assert_eq!(kind_name("StructItem"), "STRUCT_ITEM");
        assert_eq!(kind_name("Macro2"), "MACRO_2");
        assert_eq!(kind_name("CompactTT"), "COMPACT_TT");
        assert_eq!(kind_name("TT"), "TT");
        assert_eq!(kind_name("identifier"), "IDENTIFIER");
        assert_eq!(kind_name("QUOTE_IDENTIFIER"), "QUOTE_IDENTIFIER");
        assert_eq!(
            kind_name("ExpressionCodeFragmentElement"),
            "EXPRESSION_CODE_FRAGMENT_ELEMENT"
        );
    }

    #[test]
    fn function_names() {
        assert_eq!(fn_name("StructItem"), "struct_item");
        assert_eq!(fn_name("Macro2"), "macro2");
        assert_eq!(
            fn_name("Macro2FunctionLikeBody"),
            "macro2_function_like_body"
        );
        assert_eq!(fn_name("Macro_2"), "macro_2");
        assert_eq!(fn_name("Macro"), "macro_");
        assert_eq!(fn_name("default_"), "default_");
        assert_eq!(fn_name("Item_with_recover"), "item_with_recover");
        assert_eq!(fn_name("CompactTT"), "compact_tt");
        assert_eq!(fn_name("parsePathIdent"), "parse_path_ident");
        assert_eq!(fn_name("try"), "try_");
        assert_eq!(fn_name("TYPE_KW"), "type_kw");
        assert_eq!(fn_name("SELF"), "self_");
    }

    #[test]
    fn camel_and_class_names() {
        assert_eq!(upper_camel("NO_TYPE_ARGS"), "NoTypeArgs");
        assert_eq!(upper_camel("ON"), "On");
        assert_eq!(
            simple_class_name("org.rust.lang.core.stubs.RsPlaceholderStub<?>"),
            "RsPlaceholderStub"
        );
        assert_eq!(simple_class_name("RsElement"), "RsElement");
    }
}
