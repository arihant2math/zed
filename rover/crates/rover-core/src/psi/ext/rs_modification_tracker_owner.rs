//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsModificationTrackerOwner.kt

use std::sync::Arc;

use rover_base::mod_tracker::AtomicModificationCounter;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsMacro, RsMacro2, RsMacroCall};

use crate::macros::rs_expanded_element::RsExpandedElement;
use crate::psi::element::{
    AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode, is_expanded_element_kind,
};

/// An element that holds its own modification tracker, mostly to invalidate cached type
/// inference results without bumping the Rust structure modification tracker.
pub trait RsModificationTrackerOwner: RsElement {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter>;

    /// Increments the local modification counter if the change of `element` allows it. If and
    /// only if `false` is returned, the Rust structure modification tracker is incremented
    /// instead.
    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool;
}

any_rs_enum! {
    $ dispatch_modification_tracker_owner;
    /// An IntelliJ-Rust `RsModificationTrackerOwner`.
    AnyRsModificationTrackerOwner {
        Function(RsFunction) = FUNCTION,
        MacroCall(RsMacroCall) = MACRO_CALL,
        Macro(RsMacro) = MACRO,
        Macro2(RsMacro2) = MACRO_2,
    }
}

impl RsModificationTrackerOwner for AnyRsModificationTrackerOwner {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        dispatch_modification_tracker_owner!(self, |it| it.modification_tracker(db))
    }

    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        dispatch_modification_tracker_owner!(self, |it| it.inc_modification_count(db, element))
    }
}

pub trait RsModificationTrackerOwnerExt: PsiElement {
    /// The nearest context (the element itself unless `strict`) that is an item, a macro call
    /// or a macro, if it is a modification tracker owner. Contexts are computed without index
    /// access, which is slow during PSI event processing.
    fn find_modification_tracker_owner(
        &self,
        db: &RoverDb,
        strict: bool,
    ) -> Option<AnyRsModificationTrackerOwner>;
}

impl<T: PsiElement + ?Sized> RsModificationTrackerOwnerExt for T {
    fn find_modification_tracker_owner(
        &self,
        db: &RoverDb,
        strict: bool,
    ) -> Option<AnyRsModificationTrackerOwner> {
        let mut element = if strict {
            context_without_index_access(db, &self.psi())
        } else {
            Some(self.psi())
        };
        while let Some(current) = element {
            let kind = current.raw_kind();
            if AnyRsItemElement::can_cast(kind)
                || RsMacroCall::can_cast(kind)
                || RsMacro::can_cast(kind)
            {
                return AnyRsModificationTrackerOwner::from_psi_node(current);
            }
            element = context_without_index_access(db, &current);
        }
        None
    }
}

/// The context of `element` computed without index access.
fn context_without_index_access(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
) -> Option<PsiNode<RsNode>> {
    if is_expanded_element_kind(element.raw_kind()) {
        element.get_context_impl(db, true)
    } else {
        element.parent(db)
    }
}
