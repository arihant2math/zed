//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsNameSuggestions.kt

use indexmap::IndexSet;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr};
use rustc_hash::FxHashSet;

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
        todo!()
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
    todo!()
}

fn finalize_name_selection(
    db: &RoverDb,
    context: &impl PsiElement,
    names: IndexSet<String>,
    additional_names_in_scope: &FxHashSet<String>,
) -> SuggestedNames {
    todo!()
}

fn ty_suggested_names(db: &RoverDb, ty: &Ty) -> IndexSet<String> {
    todo!()
}

/// Adds the snake case forms of the suggestions derived from `name` that are valid and useful
/// variable names.
fn add_name(names: &mut IndexSet<String>, name: Option<&str>) {
    todo!()
}

/// The names derived from the words of `name`, IntelliJ's `NameUtil.getSuggestionsByName`
/// without prefix, suffix and pluralization, e.g. `fooBarBaz`, `barBaz` and `baz`.
fn get_suggestions_by_name(name: &str) -> Vec<String> {
    todo!()
}

fn name_for_call(db: &RoverDb, expr: &PsiNode<RsCallExpr>) -> Vec<String> {
    todo!()
}

/// The names bound or referenced in the function enclosing `expr`, which new names must not
/// shadow.
fn find_names_in_local_scope(db: &RoverDb, expr: &impl PsiElement) -> FxHashSet<String> {
    todo!()
}
