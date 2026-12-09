//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsNameSuggestions.kt

use indexmap::IndexSet;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsNamedElement, RsReferenceElementBase};
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsExpr, RsFunction, RsPatBinding, RsPath, RsStructLiteralField, RsValueArgumentList,
};
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rustc_hash::FxHashSet;

use crate::inspections::lints::rs_naming_inspection::RsNamingInspectionStringExt;
use crate::refactoring::introduce_variable::rs_introduce_variable_handler::IntroduceVariableTestmarks;
use crate::utils::call_info::CallInfo;

/// The names suggested for a new binding: the preferred `default` name, free in the scope of
/// the binding, and `all` suggestions in order of preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedNames {
    pub default: String,
    pub all: IndexSet<String>,
}

/// How many numeric suffixes [`freshen_name`] tries.
pub const FRESHEN_LIMIT: usize = 1000;

const USELESS_NAMES: [&str; 2] = ["new", "default"];

pub trait RsNameSuggestionsRsExprExt {
    /// Suggests names for the expression about to be bound to a local variable or a method
    /// parameter: its type if it is nominal, the name of the parameter it is an argument for,
    /// the function and its enclosing namespace if it is a call, and the field name if it
    /// initializes a struct literal field. Names already bound in the local scope are not
    /// suggested.
    fn suggested_names(&self, db: &RoverDb) -> SuggestedNames;
}

impl RsNameSuggestionsRsExprExt for PsiNode<RsExpr> {
    fn suggested_names(&self, db: &RoverDb) -> SuggestedNames {
        let mut names = ty_suggested_names(db, &self.type_(db));

        let parent = self.parent(db);
        if let Some(arguments) = parent
            .as_ref()
            .and_then(|it| it.cast::<RsValueArgumentList>())
        {
            let call = arguments
                .ancestor_strict::<PsiNode<RsCallExpr>>(db)
                .and_then(|call| CallInfo::resolve_rs_call_expr(db, &call));
            if let Some(call) = call {
                let key = self.node_key();
                let index = arguments
                    .syntax_node(db)
                    .expr_list()
                    .position(|it| PsiNode::new(it).node_key() == key);
                let parameter_name = index
                    .and_then(|index| call.parameters.get(index))
                    .and_then(|it| it.pattern.as_deref());
                add_name(&mut names, parameter_name);
            }
        }

        if let Some(call) = self.cast::<RsCallExpr>() {
            for name in name_for_call(db, &call) {
                add_name(&mut names, Some(&name));
            }
        }

        if let Some(field) = parent.and_then(|it| it.cast::<RsStructLiteralField>()) {
            let name = field
                .syntax_node(db)
                .identifier()
                .map(|it| it.text().to_owned());
            add_name(&mut names, name.as_deref());
        }

        finalize_name_selection(db, self, names, &FxHashSet::default())
    }
}

pub trait RsNameSuggestionsTyExt {
    /// Suggests names for a binding of the type in `context`, avoiding the names bound in the
    /// local scope and `additional_names_in_scope`.
    fn suggested_names(
        &self,
        db: &RoverDb,
        context: &impl PsiElement,
        additional_names_in_scope: &FxHashSet<String>,
    ) -> SuggestedNames;
}

impl RsNameSuggestionsTyExt for Ty {
    fn suggested_names(
        &self,
        db: &RoverDb,
        context: &impl PsiElement,
        additional_names_in_scope: &FxHashSet<String>,
    ) -> SuggestedNames {
        let names = ty_suggested_names(db, self);
        finalize_name_selection(db, context, names, additional_names_in_scope)
    }
}

/// `name` if it is not in `used_names`, otherwise `name` with the first numeric suffix (or the
/// first increment of its numeric suffix) not in `used_names`.
pub fn freshen_name(name: &str, used_names: &FxHashSet<String>) -> String {
    if !used_names.contains(name) {
        return name.to_owned();
    }

    let name_without_number = name.trim_end_matches(|it: char| it.is_ascii_digit());
    let number_suffix = &name[name_without_number.len()..];
    let (name_without_number, start_index) = if number_suffix.is_empty() {
        (name, 1)
    } else {
        match number_suffix.parse::<usize>() {
            Ok(index) => (name_without_number, index),
            Err(_) => (name, 1),
        }
    };

    (start_index..)
        .take(FRESHEN_LIMIT)
        .map(|it| format!("{name_without_number}{it}"))
        .find(|it| !used_names.contains(it))
        .unwrap_or_else(|| name.to_owned())
}

fn finalize_name_selection(
    db: &RoverDb,
    context: &impl PsiElement,
    mut names: IndexSet<String>,
    additional_names_in_scope: &FxHashSet<String>,
) -> SuggestedNames {
    let top_name = names.first().map_or("x", String::as_str);
    let mut used_names = find_names_in_local_scope(db, context);
    used_names.extend(additional_names_in_scope.iter().cloned());

    let default = freshen_name(top_name, &used_names);
    names.retain(|it| !used_names.contains(it));
    SuggestedNames {
        default,
        all: names,
    }
}

fn ty_suggested_names(db: &RoverDb, ty: &Ty) -> IndexSet<String> {
    let mut names = IndexSet::new();
    match ty.kind() {
        TyKind::Integer(..) => add_name(&mut names, Some("i")),
        TyKind::TypeParameter(it) => add_name(&mut names, it.name(db).as_deref()),
        TyKind::Adt(it) => add_name(&mut names, it.item.name(db).as_deref()),
        TyKind::TraitObject(it) => {
            for trait_ in &it.traits {
                add_name(&mut names, trait_.element.name(db).as_deref());
            }
        }
        _ => {}
    }
    names
}

/// Adds the snake case forms of the suggestions derived from `name` that are valid and useful
/// variable names.
fn add_name(names: &mut IndexSet<String>, name: Option<&str>) {
    let Some(name) = name else { return };
    if USELESS_NAMES.contains(&name) || !is_valid_rust_variable_identifier(name) {
        return;
    }
    for suggestion in get_suggestions_by_name(name) {
        if USELESS_NAMES.contains(&suggestion.as_str())
            || !IntroduceVariableTestmarks::INVALID_NAME_PART
                .hit_on_false(is_valid_rust_variable_identifier(&suggestion))
        {
            continue;
        }
        names.insert(suggestion.to_snake_case(false));
    }
}

/// The names derived from the words of `name`, IntelliJ's `NameUtil.getSuggestionsByName`
/// without prefix, suffix and pluralization, e.g. `fooBarBaz`, `barBaz` and `baz`.
fn get_suggestions_by_name(name: &str) -> Vec<String> {
    let words = name_to_word_list(name);
    let mut suggestions = Vec::new();
    for word_count in 1..=words.len() {
        let start_word = words[words.len() - word_count];
        if !start_word.chars().next().is_some_and(is_identifier_start) {
            continue;
        }
        suggestions.push(compound_suggestion(&words, word_count, true));
        suggestions.push(compound_suggestion(&words, word_count, false));
    }
    suggestions
}

/// Whether `c` can start an identifier, `_` excluded.
fn is_identifier_start(c: char) -> bool {
    c != '_' && (c.is_alphabetic() || c == '$')
}

/// The last `word_count` of `words` joined in lower camel case, dropping the standalone
/// underscores between them if `skip_underscores`.
fn compound_suggestion(words: &[&str], word_count: usize, skip_underscores: bool) -> String {
    let first = words.len() - word_count;
    let mut result = words[first].to_lowercase();
    for i in first + 1..words.len() {
        let prev_word = words[i - 1];
        let mut word = words[i].to_owned();
        if prev_word.ends_with('_') {
            word = word.to_lowercase();
        }
        if skip_underscores {
            if word == "_" {
                continue;
            }
            if prev_word == "_" {
                word = capitalize(&word);
            }
        }
        result.push_str(&word);
    }
    result
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// IntelliJ's `NameUtilCore.nameToWordList`: the words of a name, split at changes of the
/// case and between letters, digits and other characters.
fn name_to_word_list(name: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let mut words = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let word_start = index;
        let (mut upper, mut lower, mut digits, mut special) = (0, 0, 0, 0);
        while index < chars.len() {
            let c = chars[index].1;
            if c.is_numeric() {
                if upper > 0 || lower > 0 || special > 0 {
                    break;
                }
                digits += 1;
            } else if c.is_uppercase() {
                if lower > 0 || digits > 0 || special > 0 {
                    break;
                }
                upper += 1;
            } else if c.is_lowercase() {
                if digits > 0 || special > 0 {
                    break;
                }
                if upper > 1 {
                    index -= 1;
                    break;
                }
                lower += 1;
            } else {
                if upper > 0 || lower > 0 || digits > 0 {
                    break;
                }
                special += 1;
            }
            index += 1;
        }
        let start = chars[word_start].0;
        let end = chars.get(index).map_or(name.len(), |it| it.0);
        let word = &name[start..end];
        if !word.trim().is_empty() {
            words.push(word);
        }
    }
    words
}

fn name_for_call(db: &RoverDb, expr: &PsiNode<RsCallExpr>) -> Vec<String> {
    let Some(path_element) = expr.syntax_node(db).expr() else {
        return Vec::new();
    };
    if let RsExpr::PathExpr(path_expr) = &path_element {
        let Some(path) = path_expr.path() else {
            return Vec::new();
        };
        // `path.path.identifier` gives us the x's out of: Xxx::<T>::yyy
        return [
            path.identifier(),
            path.path().and_then(|it| it.identifier()),
        ]
        .into_iter()
        .flatten()
        .map(|it| it.text().to_owned())
        .collect();
    }
    vec![path_element.syntax().text().to_string()]
}

/// The names bound or referenced in the function enclosing `expr`, which new names must not
/// shadow.
fn find_names_in_local_scope(db: &RoverDb, expr: &impl PsiElement) -> FxHashSet<String> {
    let Some(function_scope) = expr.ancestor_or_self::<PsiNode<RsFunction>>(db) else {
        return FxHashSet::default();
    };

    // Existing names should not be shadowed.
    // For example, see https://github.com/intellij-rust/intellij-rust/issues/2919
    function_scope
        .syntax(db)
        .descendants()
        .skip(1)
        .filter_map(|node| {
            if let Some(path) = RsPath::cast(node.clone()) {
                RsReferenceElementBase::reference_name(&PsiNode::new(path), db)
            } else {
                let binding = RsPatBinding::cast(node)?;
                PsiNode::new(binding).name(db)
            }
        })
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(names: &[&str]) -> FxHashSet<String> {
        names.iter().map(|it| it.to_string()).collect()
    }

    #[test]
    fn freshen_unused_name() {
        assert_eq!(freshen_name("foo", &used(&["bar"])), "foo");
    }

    #[test]
    fn freshen_adds_and_increments_suffix() {
        assert_eq!(freshen_name("foo", &used(&["foo"])), "foo1");
        assert_eq!(freshen_name("foo", &used(&["foo", "foo1"])), "foo2");
        assert_eq!(freshen_name("foo1", &used(&["foo1"])), "foo2");
        assert_eq!(freshen_name("x007", &used(&["x007"])), "x7");
    }

    #[test]
    fn splits_names_into_words() {
        assert_eq!(name_to_word_list("fooBarBaz"), ["foo", "Bar", "Baz"]);
        assert_eq!(name_to_word_list("HTTPServer"), ["HTTP", "Server"]);
        assert_eq!(name_to_word_list("foo_bar2"), ["foo", "_", "bar", "2"]);
    }

    #[test]
    fn suggestions_by_name() {
        assert_eq!(
            get_suggestions_by_name("FooBarBaz"),
            ["baz", "baz", "barBaz", "barBaz", "fooBarBaz", "fooBarBaz"]
        );
        assert_eq!(
            get_suggestions_by_name("foo_bar"),
            ["bar", "bar", "fooBar", "foo_bar"]
        );
    }

    #[test]
    fn added_names_are_snake_case() {
        let mut names = IndexSet::new();
        add_name(&mut names, Some("FooBar"));
        add_name(&mut names, Some("new"));
        add_name(&mut names, None);
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["bar", "foo_bar"]);
    }
}
