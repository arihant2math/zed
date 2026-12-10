//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLint.kt

use rover_core::psi::element::{FromPsiNode, PsiElement};
use rover_core::psi::ext::{
    AnyRsDocAndAttributeOwner, AnyRsMod, RsDocAndAttributeOwnerExt as _, RsMetaItemExt as _,
    RsMetaItemRsMetaItemPsiOrStubExt as _, RsModExt as _,
};
use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::inspections::lints::rs_lint_level::RsLintLevel;

/// Rust lints.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsLint {
    // Rustc lints
    // warnings
    NonSnakeCase,
    NonCamelCaseTypes,
    NonUpperCaseGlobals,
    Deprecated,
    UnusedVariables,
    UnusedImports,
    UnusedMut,
    UnreachablePattern,
    WhileTrue,
    UnreachableCode,
    BareTraitObjects,
    NonShorthandFieldPatterns,
    UnusedQualifications,
    UnusedMustUse,
    RedundantSemicolons,
    UnusedLabels,
    PathStatements,
    // errors
    UnknownCrateTypes,
    // Clippy lints
    NeedlessLifetimes,
    DoubleMustUse,
    WrongSelfConvention,
    UnnecessaryCast,
    /// A lint reported by an external linter, identified by its code.
    ExternalLinterLint(SmolStr),
}

impl RsLint {
    pub fn id(&self) -> &str {
        match self {
            RsLint::NonSnakeCase => "non_snake_case",
            RsLint::NonCamelCaseTypes => "non_camel_case_types",
            RsLint::NonUpperCaseGlobals => "non_upper_case_globals",
            RsLint::Deprecated => "deprecated",
            RsLint::UnusedVariables => "unused_variables",
            RsLint::UnusedImports => "unused_imports",
            RsLint::UnusedMut => "unused_mut",
            RsLint::UnreachablePattern => "unreachable_patterns",
            RsLint::WhileTrue => "while_true",
            RsLint::UnreachableCode => "unreachable_code",
            RsLint::BareTraitObjects => "bare_trait_objects",
            RsLint::NonShorthandFieldPatterns => "non_shorthand_field_patterns",
            RsLint::UnusedQualifications => "unused_qualifications",
            RsLint::UnusedMustUse => "unused_must_use",
            RsLint::RedundantSemicolons => "redundant_semicolons",
            RsLint::UnusedLabels => "unused_labels",
            RsLint::PathStatements => "path_statements",
            RsLint::UnknownCrateTypes => "unknown_crate_types",
            RsLint::NeedlessLifetimes => "clippy::needless_lifetimes",
            RsLint::DoubleMustUse => "clippy::double_must_use",
            RsLint::WrongSelfConvention => "clippy::wrong_self_convention",
            RsLint::UnnecessaryCast => "clippy::unnecessary_cast",
            RsLint::ExternalLinterLint(id) => id,
        }
    }

    fn group_ids(&self) -> &'static [&'static str] {
        const NONSTANDARD_STYLE: &[&str] = &["bad_style", "nonstandard_style"];
        const UNUSED: &[&str] = &["unused"];
        const CLIPPY_COMPLEXITY: &[&str] = &["clippy::complexity", "clippy::all", "clippy"];
        const CLIPPY_STYLE: &[&str] = &["clippy::style", "clippy::all", "clippy"];
        match self {
            RsLint::NonSnakeCase | RsLint::NonCamelCaseTypes | RsLint::NonUpperCaseGlobals => {
                NONSTANDARD_STYLE
            }
            RsLint::UnusedVariables
            | RsLint::UnusedImports
            | RsLint::UnusedMut
            | RsLint::UnreachablePattern
            | RsLint::UnusedMustUse
            | RsLint::RedundantSemicolons
            | RsLint::UnusedLabels
            | RsLint::PathStatements => UNUSED,
            RsLint::BareTraitObjects => &["rust_2018_idioms"],
            RsLint::NeedlessLifetimes | RsLint::UnnecessaryCast => CLIPPY_COMPLEXITY,
            RsLint::DoubleMustUse | RsLint::WrongSelfConvention => CLIPPY_STYLE,
            RsLint::Deprecated
            | RsLint::WhileTrue
            | RsLint::UnreachableCode
            | RsLint::NonShorthandFieldPatterns
            | RsLint::UnusedQualifications
            | RsLint::UnknownCrateTypes
            | RsLint::ExternalLinterLint(_) => &[],
        }
    }

    fn default_level(&self) -> RsLintLevel {
        match self {
            RsLint::UnknownCrateTypes => RsLintLevel::Deny,
            _ => RsLintLevel::Warn,
        }
    }

    /// Returns the level of the lint for the given PSI element.
    pub fn level_for(&self, db: &RoverDb, el: &impl PsiElement) -> RsLintLevel {
        self.explicit_level(db, el)
            .or_else(|| self.super_mods_level(db, el))
            .unwrap_or_else(|| self.default_level())
    }

    /// The level set by the innermost lint attribute (`#[allow(..)]`, `#[expect(..)]`, ...)
    /// naming the lint or one of its groups on `el` or its contexts.
    pub fn explicit_level(&self, db: &RoverDb, el: &impl PsiElement) -> Option<RsLintLevel> {
        let id = self.id();
        let group_ids = self.group_ids();
        el.contexts(db)
            .filter_map(AnyRsDocAndAttributeOwner::from_psi_node)
            .flat_map(|owner| owner.query_attributes(db).meta_items.into_iter().rev())
            .filter(|meta_item| {
                meta_item.meta_item_args(db).is_some_and(|args| {
                    args.meta_item_list(db).iter().any(|item| {
                        item.id(db)
                            .is_some_and(|item_id| item_id == id || group_ids.contains(&&*item_id))
                    })
                })
            })
            .find_map(|meta_item| RsLintLevel::for_attribute(&meta_item.name(db)?))
    }

    fn super_mods_level(&self, db: &RoverDb, el: &impl PsiElement) -> Option<RsLintLevel> {
        el.contexts(db)
            .filter_map(AnyRsMod::from_psi_node)
            .last()?
            .super_mods(db)
            .iter()
            .find_map(|mod_| self.explicit_level(db, mod_))
    }
}
