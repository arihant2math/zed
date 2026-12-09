//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/codeVision/RsImplementationsCodeVisionProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::is_unit_test_mode;
use rover_core::presentation::get_presentation;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsNamedElement, RsAbstractable, RsAbstractableExt, RsAbstractableOwner,
    RsNamedElement, RsTraitItemExt,
};
use rover_db::{CacheKey, CacheNs, Deps, RoverDb};
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTraitItem;

use crate::framework::NavigationTarget;
use crate::hints::code_vision::RsReferenceCodeVisionProvider;

const IMPL_CACHE_KEY: CacheNs = CacheNs::new("IMPL_CACHE_KEY");

/// Shows the number of implementations of traits and of overrides of trait items above them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsImplementationsCodeVisionProvider {
    /// The `org.rust.code.vision.implementation` registry key.
    pub implementation_enabled: bool,
}

impl RsImplementationsCodeVisionProvider {
    pub const ID: &'static str = "rust.inheritors";

    pub fn id(&self) -> &'static str {
        Self::ID
    }

    /// The ids of the providers this one is ordered after.
    pub fn relative_orderings(&self) -> Vec<&'static str> {
        vec![RsReferenceCodeVisionProvider::ID]
    }

    pub fn accepts_file(&self, file: &AnyRsElement) -> bool {
        matches!(file, AnyRsElement::File(_))
    }

    pub fn accepts_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        if !is_unit_test_mode() && !self.implementation_enabled {
            return false;
        }

        if element.kind() == SyntaxKind::TRAIT_ITEM {
            return true;
        }
        match AnyRsAbstractable::from_psi_node(element.psi()) {
            Some(abstractable) => {
                matches!(abstractable.owner(db), RsAbstractableOwner::Trait(_))
            }
            None => false,
        }
    }

    pub fn get_hint(&self, db: &RoverDb, element: &AnyRsElement) -> Option<String> {
        let abstractable = AnyRsAbstractable::from_psi_node(element.psi());
        if element.kind() != SyntaxKind::TRAIT_ITEM && abstractable.is_none() {
            return None;
        }

        let implementation_count = implementation_count(db, element);
        if implementation_count == 0 {
            return None;
        }

        let key = match abstractable {
            Some(abstractable) if !abstractable.is_abstract(db) => {
                "rust.code.vision.overrides.hint"
            }
            _ => "rust.code.vision.implementation.hint",
        };
        Some(RsBundle::message(key, &[&implementation_count]))
    }

    /// The targets to choose from when the hint is clicked.
    pub fn handle_click(&self, db: &RoverDb, element: &AnyRsElement) -> Vec<NavigationTarget> {
        let Some(named_element) = AnyRsNamedElement::from_psi_node(element.psi()) else {
            return Vec::new();
        };
        if named_element.name(db).is_none() {
            return Vec::new();
        }

        get_implementations(db, element)
            .iter()
            .filter_map(|implementation| navigation_target(db, implementation))
            .collect()
    }
}

fn navigation_target(db: &RoverDb, element: &AnyRsElement) -> Option<NavigationTarget> {
    let psi = element.psi();
    let presentation = get_presentation(db, element);
    let name = presentation.presentable_text.or_else(|| {
        AnyRsNamedElement::from_psi_node(psi.clone())
            .and_then(|named| named.name(db))
            .map(|name| name.to_string())
    });
    let mut target =
        NavigationTarget::new(psi.file_id()?, psi.text_range(), name.unwrap_or_default());
    target.focus_range = support::token(&psi.syntax(db), SyntaxKind::IDENTIFIER.raw())
        .map(|identifier| identifier.text_range());
    target.kind = presentation.icon.map(|icon| icon.kind);
    target.container_name = presentation.location_string.map(Into::into);
    target.element = Some(psi.node_key());
    Some(target)
}

fn get_implementations(db: &RoverDb, element: &AnyRsElement) -> Vec<AnyRsElement> {
    if let Some(trait_item) = element.cast::<PsiNode<RsTraitItem>>() {
        return RsTraitItemExt::search_for_implementations(&trait_item, db)
            .iter()
            .filter_map(|implementation| AnyRsElement::from_psi_node(implementation.psi()))
            .collect();
    }
    match AnyRsAbstractable::from_psi_node(element.psi()) {
        Some(abstractable) => RsAbstractableExt::search_for_implementations(&abstractable, db)
            .iter()
            .filter_map(|implementation| AnyRsElement::from_psi_node(implementation.psi()))
            .collect(),
        None => Vec::new(),
    }
}

fn count_implementations(db: &RoverDb, element: &AnyRsElement) -> usize {
    get_implementations(db, element).len()
}

/// The number of implementations of `element`, cached until the next structure modification.
fn implementation_count(db: &RoverDb, element: &AnyRsElement) -> usize {
    db.cached(
        CacheKey::new(IMPL_CACHE_KEY, element.node_key()),
        Deps::RUST_STRUCTURE,
        || count_implementations(db, element),
    )
}
