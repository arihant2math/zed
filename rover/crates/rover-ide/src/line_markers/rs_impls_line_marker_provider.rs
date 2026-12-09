//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsImplsLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_base::user_data::Key;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsNameIdentifierOwner,
    RsStructOrEnumItemElementExt, RsTraitItemExt,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsStructItem, RsTraitItem};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::GutterIconAlignment;
use crate::line_markers::{RsLineMarkerInfo, RsLineMarkerInfoUtils};

/// Annotates trait declaration with an icon on the gutter that allows to jump to
/// its implementations.
///
/// See [`crate::navigation::goto::RsImplsSearch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsImplsLineMarkerProvider;

impl RsImplsLineMarkerProvider {
    /// The texts of the implementations rendered by the last click on the icon, for tests.
    pub const RENDERED_IMPLS: Key<Vec<String>> = Key::new("RENDERED_IMPLS");

    pub fn name(&self) -> String {
        RsBundle::message("gutter.rust.implemented.item.name", &[])
    }

    pub fn icon(&self) -> RsIcon {
        RsIcons::IMPLEMENTED
    }

    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        _element: &SyntaxElement,
    ) -> Option<RsLineMarkerInfo> {
        None
    }

    /// Markers for the elements that have implementations. An icon is shown even if there are
    /// none, the targets are calculated by [`RsImplsLineMarkerProvider::impls_query`] only when
    /// the icon is clicked.
    pub fn collect_slow_line_markers(
        &self,
        db: &RoverDb,
        elements: &[SyntaxElement],
    ) -> Vec<RsLineMarkerInfo> {
        elements
            .iter()
            .filter(|el| is_implementable_identifier(db, el))
            .map(|el| {
                RsLineMarkerInfoUtils::create(
                    el.text_range(),
                    self.icon(),
                    None,
                    GutterIconAlignment::Left,
                    || RsBundle::message("gutter.rust.implemented.item.tooltip", &[]),
                )
            })
            .collect()
    }

    /// The implementations of the item `psi` is the identifier of, or `None` if `psi` is not
    /// an identifier of an item that can be implemented.
    pub fn impls_query(db: &RoverDb, psi: &SyntaxElement) -> Option<Vec<AnyRsElement>> {
        let impls = match ImplsTarget::find(db, psi)? {
            ImplsTarget::Trait(trait_item) => {
                RsTraitItemExt::search_for_implementations(&trait_item, db)
                    .iter()
                    .map(PsiElement::psi)
                    .collect::<Vec<_>>()
            }
            ImplsTarget::Struct(struct_item) => {
                RsStructOrEnumItemElementExt::search_for_implementations(&struct_item, db)
                    .iter()
                    .map(PsiElement::psi)
                    .collect()
            }
            ImplsTarget::Enum(enum_item) => {
                RsStructOrEnumItemElementExt::search_for_implementations(&enum_item, db)
                    .iter()
                    .map(PsiElement::psi)
                    .collect()
            }
            ImplsTarget::Abstractable(abstractable) => {
                RsAbstractableExt::search_for_implementations(&abstractable, db)
                    .iter()
                    .map(PsiElement::psi)
                    .collect()
            }
        };
        Some(
            impls
                .into_iter()
                .filter_map(AnyRsElement::from_psi_node)
                .collect(),
        )
    }
}

/// The item whose implementations are searched for, found without running the search.
enum ImplsTarget {
    Trait(PsiNode<RsTraitItem>),
    Struct(PsiNode<RsStructItem>),
    Enum(PsiNode<RsEnumItem>),
    Abstractable(AnyRsAbstractable),
}

impl ImplsTarget {
    fn find(db: &RoverDb, psi: &SyntaxElement) -> Option<ImplsTarget> {
        let parent = PsiNode::<RsNode>::new(RsNode::from(psi.parent()?));
        let is_identifier = |identifier: Option<SyntaxToken>| matches!(psi, SyntaxElement::Token(token) if Some(token) == identifier.as_ref());

        // For performance reasons (see `LineMarkerProvider.getLineMarkerInfo`) the line marker
        // is added only to leaf elements
        if let Some(trait_item) = parent.cast::<RsTraitItem>() {
            return is_identifier(trait_item.syntax_node(db).identifier())
                .then_some(ImplsTarget::Trait(trait_item));
        }
        if let Some(struct_item) = parent.cast::<RsStructItem>() {
            return is_identifier(struct_item.syntax_node(db).identifier())
                .then_some(ImplsTarget::Struct(struct_item));
        }
        if let Some(enum_item) = parent.cast::<RsEnumItem>() {
            return is_identifier(enum_item.syntax_node(db).identifier())
                .then_some(ImplsTarget::Enum(enum_item));
        }
        let abstractable = AnyRsAbstractable::from_psi_node(parent)?;
        (is_identifier(abstractable.name_identifier(db))
            && matches!(abstractable.owner(db), RsAbstractableOwner::Trait(_)))
        .then_some(ImplsTarget::Abstractable(abstractable))
    }
}

fn is_implementable_identifier(db: &RoverDb, el: &SyntaxElement) -> bool {
    ImplsTarget::find(db, el).is_some()
}
