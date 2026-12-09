//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/RsCfgFeatureReferenceProvider.kt

use rover_base::text::TextRange;
use rover_core::injected::ElementManipulator;
use rover_core::injected::rs_string_literal_manipulator::RsStringLiteralManipulator;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKindKind};
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::TomlKeySegment;

use crate::resolve::cargo_toml_name_resolution::CargoTomlNameResolutionExt;
use crate::toml::util::UtilPackageExt;

/// Consider "main.rs":
/// ```text
/// #[cfg(feature = "foo")]
///                //^ Provides a reference for "foo"
/// fn foo() {}
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgFeatureReferenceProvider;

impl RsCfgFeatureReferenceProvider {
    pub fn get_references_by_element(
        &self,
        element: &SyntaxNode,
    ) -> Vec<RsCfgFeatureReferenceReference> {
        match RsLitExpr::cast(element.clone()) {
            Some(literal) => vec![RsCfgFeatureReferenceReference::new(PsiNode::new(literal))],
            None => Vec::new(),
        }
    }
}

/// A reference from a feature name in `cfg(feature = "...")` to the feature declared in the
/// `Cargo.toml` of the containing package.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsCfgFeatureReferenceReference {
    element: PsiNode<RsLitExpr>,
}

impl RsCfgFeatureReferenceReference {
    pub fn new(element: PsiNode<RsLitExpr>) -> RsCfgFeatureReferenceReference {
        RsCfgFeatureReferenceReference { element }
    }

    pub fn element(&self) -> &PsiNode<RsLitExpr> {
        &self.element
    }

    pub fn range_in_element(&self, db: &RoverDb) -> TextRange {
        RsStringLiteralManipulator.get_range_in_element(db, &self.element)
    }

    pub fn multi_resolve(&self, db: &RoverDb) -> Vec<TomlKeySegment> {
        let Some(literal) = self.element.syntax_node(db).kind() else {
            return Vec::new();
        };
        if !matches!(literal.kind, RsLiteralKindKind::String { .. }) {
            return Vec::new();
        }
        let Some(literal_value) = literal.text_value() else {
            return Vec::new();
        };
        let Some(toml) = self
            .element
            .containing_cargo_package(db)
            .and_then(|package| package.get_package_cargo_toml_file(db))
        else {
            return Vec::new();
        };
        toml.resolve_feature(&literal_value, false)
    }
}
