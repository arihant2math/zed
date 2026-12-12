//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/RsCfgFeatureCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsElementExt;
use rover_db::RoverDb;
use rover_ide::completion::rs_completion_provider::RsCompletionProvider;
use rover_ide::completion::utils::RustStringLiteralInsertionHandler;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::TomlKeySegment;

use crate::resolve::cargo_toml_name_resolution::CargoTomlNameResolutionExt;
use crate::toml::util::UtilPackageExt;

/// Completes cargo features in Rust cfg attributes:
/// ```rust,ignore
/// #[cfg(feature = "<caret>")]
/// fn foo() {}
/// ```
///
/// See `RsCfgFeatureReferenceProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgFeatureCompletionProvider;

impl CompletionProvider for RsCfgFeatureCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(parent) = parameters.position.parent() else {
            return;
        };
        let Some(element) = PsiNode::new(RsNode::from(parent)).ancestor_or_self::<AnyRsElement>(db)
        else {
            return;
        };
        let Some(pkg) = element.containing_cargo_package(db) else {
            return;
        };
        let Some(pkg_toml) = pkg.get_package_cargo_toml_file(db) else {
            return;
        };

        for feature in pkg_toml.all_features(false) {
            result.add_element(rust_lookup_element_for_feature(&feature));
        }
    }
}

impl RsCompletionProvider for RsCfgFeatureCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::inside_any_cfg_flag_value("feature").into()
    }
}

/// A feature item quoted by `RustStringLiteralInsertionHandler` unless inserted into a string
/// literal.
fn rust_lookup_element_for_feature(feature: &TomlKeySegment) -> LookupElement {
    LookupElement::create(feature.syntax().text())
        .with_psi_element(feature.syntax().node_key())
        .with_insert_handler(RustStringLiteralInsertionHandler)
}
