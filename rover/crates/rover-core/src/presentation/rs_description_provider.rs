//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/RsDescriptionProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::utils::UtilsStringExt;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;

use crate::presentation::PresentationInfoExt;
use crate::psi::element::{AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement};
use crate::psi::ext::{RsMod, RsNamedElement, RsQualifiedNamedElementExt};

/// The place an element description is requested for, IntelliJ's `ElementDescriptionLocation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementDescriptionLocation {
    UsageViewNodeText,
    UsageViewShortName,
    UsageViewLongName,
    HighlightUsages,
    UsageViewType,
    Refactoring { include_parent: bool },
    Other,
}

/// Describes Rust elements in usage views, usage highlighting and refactoring messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsDescriptionProvider;

impl RsDescriptionProvider {
    pub fn get_element_description(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        location: ElementDescriptionLocation,
    ) -> Option<String> {
        match location {
            ElementDescriptionLocation::UsageViewNodeText
            | ElementDescriptionLocation::UsageViewShortName
            | ElementDescriptionLocation::UsageViewLongName
            | ElementDescriptionLocation::HighlightUsages => self.default_description(db, element),
            ElementDescriptionLocation::UsageViewType => usage_view_type(db, element),
            ElementDescriptionLocation::Refactoring { include_parent } => {
                self.refactoring_description(db, element, include_parent)
            }
            ElementDescriptionLocation::Other => None,
        }
    }

    fn default_description(&self, db: &RoverDb, element: &AnyRsElement) -> Option<String> {
        if let Some(module) = AnyRsMod::from_psi_node(element.psi()) {
            return module.mod_name(db).map(|name| name.to_string());
        }
        AnyRsNamedElement::from_psi_node(element.psi())?
            .name(db)
            .map(|name| name.to_string())
    }

    fn refactoring_description(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        include_parent: bool,
    ) -> Option<String> {
        let type_ = usage_view_type(db, element)
            .or_else(|| (element.kind() == SyntaxKind::FILE).then(|| "file".to_owned()))
            .unwrap_or_default();
        let element_name = self.default_description(db, element)?;

        let name = if include_parent {
            match AnyRsMod::from_psi_node(element.psi()) {
                Some(module) => module.qualified_name(db),
                None => element
                    .parent(db)
                    .and_then(AnyRsMod::from_psi_node)
                    .and_then(|parent| parent.qualified_name(db))
                    .map(|qualified_name| {
                        RsBundle::message("0.1", &[&qualified_name, &element_name])
                    }),
            }
        } else {
            None
        };
        let name = name.unwrap_or(element_name);
        Some(format!("{type_} {}", html_emphasize(&name)))
    }
}

fn usage_view_type(db: &RoverDb, element: &AnyRsElement) -> Option<String> {
    let named = AnyRsNamedElement::from_psi_node(element.psi())?;
    named.presentation_info(db)?.type_
}

fn html_emphasize(text: &str) -> String {
    format!(
        "<b><code>{}</code></b>",
        text.escaped().replace('\n', "<br/>")
    )
}
