//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/PsiInsertionPlace.kt

use std::fmt;

use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsMod, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::AnyRsTraitOrImpl;
use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

/// A place to insert elements at, for intentions and quick fixes.
///
/// The constructors check that the place is writeable and, in some cases, slightly adjust it
/// to make writing there possible, e.g. by moving it out of a macro expansion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PsiInsertionPlace(Place);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Place {
    Before(SyntaxElement),
    After(SyntaxElement),
    Inside(SyntaxNode),
}

impl PsiInsertionPlace {
    /// The root of the tree the place is in, to start the [`SyntaxEditor`] for
    /// [`PsiInsertionPlace::insert`] with.
    pub fn root(&self) -> SyntaxNode {
        match &self.0 {
            Place::Before(anchor) | Place::After(anchor) => match anchor {
                SyntaxElement::Node(node) => node.root(),
                SyntaxElement::Token(token) => token
                    .parent()
                    .expect("invariant: a token has a parent node")
                    .root(),
            },
            Place::Inside(parent) => parent.root(),
        }
    }

    pub fn insert(&self, editor: &mut SyntaxEditor, psi_to_insert: impl Into<SyntaxElement>) {
        match &self.0 {
            Place::Before(anchor) => editor.insert_before(anchor.clone(), psi_to_insert),
            Place::After(anchor) => editor.insert_after(anchor.clone(), psi_to_insert),
            Place::Inside(parent) => editor.append_child(parent, psi_to_insert),
        }
    }

    /// Inserts the elements at the place, in order.
    pub fn insert_multiple(&self, editor: &mut SyntaxEditor, psi_to_insert: Vec<SyntaxElement>) {
        match &self.0 {
            Place::Before(anchor) => editor.insert_all_before(anchor.clone(), psi_to_insert),
            Place::After(anchor) => editor.insert_all_after(anchor.clone(), psi_to_insert),
            Place::Inside(parent) => {
                for element in psi_to_insert {
                    editor.append_child(parent, element);
                }
            }
        }
    }

    pub fn after(db: &RoverDb, anchor: &SyntaxElement) -> Option<PsiInsertionPlace> {
        todo!()
    }

    pub fn before(db: &RoverDb, anchor: &SyntaxElement) -> Option<PsiInsertionPlace> {
        todo!()
    }

    pub fn after_last_child_in(db: &RoverDb, parent: &SyntaxNode) -> Option<PsiInsertionPlace> {
        todo!()
    }

    /// If `context` is located in `mod_`, prefers the place right *before* the item containing
    /// `context`. Otherwise, inserts somewhere in `mod_`.
    pub fn for_item_in_mod_before(
        db: &RoverDb,
        mod_: &AnyRsMod,
        context: &impl RsElement,
    ) -> Option<PsiInsertionPlace> {
        todo!()
    }

    /// If `context` is located in `mod_`, prefers the place right *after* the item containing
    /// `context`. Otherwise, inserts somewhere in `mod_`.
    pub fn for_item_in_mod_after(
        db: &RoverDb,
        mod_: &AnyRsMod,
        context: &impl RsElement,
    ) -> Option<PsiInsertionPlace> {
        todo!()
    }

    fn for_item_in_mod(db: &RoverDb, mod_: &AnyRsMod) -> Option<PsiInsertionPlace> {
        todo!()
    }

    pub fn for_item_before(db: &RoverDb, context: &impl RsElement) -> Option<PsiInsertionPlace> {
        todo!()
    }

    pub fn for_item_after(db: &RoverDb, context: &impl RsElement) -> Option<PsiInsertionPlace> {
        todo!()
    }

    /// A place for an item that refers to `context`.
    pub fn for_item_in_the_scope_of(
        db: &RoverDb,
        context: &impl RsElement,
    ) -> Option<PsiInsertionPlace> {
        todo!()
    }

    /// Goes from `element` up to the macro calls it is expanded from while `condition` holds.
    fn climb_up_through_macros_while(
        db: &RoverDb,
        element: PsiNode<RsNode>,
        condition: impl FnMut(&PsiNode<RsNode>) -> bool,
    ) -> PsiNode<RsNode> {
        todo!()
    }

    pub fn for_trait_or_impl_member(
        db: &RoverDb,
        trait_or_impl: &AnyRsTraitOrImpl,
    ) -> Option<PsiInsertionPlace> {
        todo!()
    }

    fn is_editable_at(
        db: &RoverDb,
        element: &SyntaxElement,
        absolute_offset_in_file: TextSize,
    ) -> bool {
        todo!()
    }
}

impl fmt::Display for PsiInsertionPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Place::Before(anchor) => write!(f, "PsiInsertionPlace.Before(anchor = `{anchor}`)"),
            Place::After(anchor) => write!(f, "PsiInsertionPlace.After(anchor = `{anchor}`)"),
            Place::Inside(parent) => write!(f, "PsiInsertionPlace.Inside(parent = `{parent}`)"),
        }
    }
}
