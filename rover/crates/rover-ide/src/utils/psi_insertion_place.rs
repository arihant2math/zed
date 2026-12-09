//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/PsiInsertionPlace.kt

use std::fmt;

use rover_base::text::TextSize;
use rover_core::macros::{
    RsExpandedElementPsiElementExt, StickTo, find_macro_call_and_offset_expanded_from_unchecked,
};
use rover_core::psi::element::{
    AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsItemsOwner, AnyRsPossibleMacroCall, AnyRsTraitOrImpl, PsiElementExt,
    PsiElementSyntaxElementExt, RsAbstractableExt, RsAbstractableOwner, RsMetaItemExt,
    RsTraitOrImpl,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use super::psi_modification_util::PsiModificationUtil;
use crate::intentions::util::macros::intention_in_macro_util::IntentionInMacroUtil;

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
        if Self::is_editable_at(db, anchor, anchor.text_range().end()) {
            return Some(PsiInsertionPlace(Place::After(anchor.clone())));
        }
        let next_sibling = anchor.get_next_non_comment_sibling()?;
        if Self::is_editable_at(db, &next_sibling, next_sibling.text_range().start()) {
            return Some(PsiInsertionPlace(Place::Before(next_sibling)));
        }
        None
    }

    pub fn before(db: &RoverDb, anchor: &SyntaxElement) -> Option<PsiInsertionPlace> {
        if Self::is_editable_at(db, anchor, anchor.text_range().start()) {
            return Some(PsiInsertionPlace(Place::Before(anchor.clone())));
        }
        let prev_sibling = anchor.get_prev_non_comment_sibling()?;
        if Self::is_editable_at(db, &prev_sibling, prev_sibling.text_range().end()) {
            return Some(PsiInsertionPlace(Place::After(prev_sibling)));
        }
        None
    }

    pub fn after_last_child_in(db: &RoverDb, parent: &SyntaxNode) -> Option<PsiInsertionPlace> {
        if let Some(anchor) = parent.last_child_or_token() {
            return Self::after(db, &anchor);
        }
        let element = SyntaxElement::Node(parent.clone());
        if Self::is_editable_at(db, &element, parent.text_range().start()) {
            return Some(PsiInsertionPlace(Place::Inside(parent.clone())));
        }
        None
    }

    /// If `context` is located in `mod_`, prefers the place right *before* the item containing
    /// `context`. Otherwise, inserts somewhere in `mod_`.
    pub fn for_item_in_mod_before(
        db: &RoverDb,
        mod_: &AnyRsMod,
        context: &impl RsElement,
    ) -> Option<PsiInsertionPlace> {
        if context.containing_mod(db).as_ref() == Some(mod_) {
            Self::for_item_before(db, context)
        } else {
            Self::for_item_in_mod(db, mod_)
        }
    }

    /// If `context` is located in `mod_`, prefers the place right *after* the item containing
    /// `context`. Otherwise, inserts somewhere in `mod_`.
    pub fn for_item_in_mod_after(
        db: &RoverDb,
        mod_: &AnyRsMod,
        context: &impl RsElement,
    ) -> Option<PsiInsertionPlace> {
        if context.containing_mod(db).as_ref() == Some(mod_) {
            Self::for_item_after(db, context)
        } else {
            Self::for_item_in_mod(db, mod_)
        }
    }

    fn for_item_in_mod(db: &RoverDb, mod_: &AnyRsMod) -> Option<PsiInsertionPlace> {
        if let AnyRsMod::ModItem(mod_item) = mod_
            && let Some(rbrace) = mod_item.syntax_node(db).rbrace()
        {
            return Self::before(db, &SyntaxElement::Token(rbrace));
        }
        Self::after_last_child_in(db, &mod_.syntax(db))
    }

    pub fn for_item_before(db: &RoverDb, context: &impl RsElement) -> Option<PsiInsertionPlace> {
        let top_level_item = context.contexts(db).find(|it| is_free_item(db, it))?;
        let containing_mod = context.containing_mod(db)?;
        let anchor = if containing_mod.containing_file(db) == top_level_item.containing_file(db) {
            top_level_item
        } else {
            // Here, the `context` element is inside a macro expansion
            Self::climb_up_through_macros_while(db, top_level_item, |it| {
                it.start_offset() == 0.into()
            })
        };
        Self::before(db, &SyntaxElement::Node(anchor.syntax(db)))
    }

    pub fn for_item_after(db: &RoverDb, context: &impl RsElement) -> Option<PsiInsertionPlace> {
        let nearest_item = context.contexts(db).find(|it| is_free_item(db, it))?;
        let containing_mod = context.containing_mod(db)?;
        let anchor = if containing_mod.containing_file(db) == nearest_item.containing_file(db) {
            nearest_item
        } else {
            // Here, the `context` element is inside a macro expansion
            Self::climb_up_through_macros_while(db, nearest_item, |it| ends_its_file(db, it))
        };
        Self::after(db, &SyntaxElement::Node(anchor.syntax(db)))
    }

    /// A place for an item that refers to `context`.
    pub fn for_item_in_the_scope_of(
        db: &RoverDb,
        context: &impl RsElement,
    ) -> Option<PsiInsertionPlace> {
        let current_scope = context.contexts(db).find(|it| {
            it.context(db)
                .is_some_and(|parent| AnyRsItemsOwner::from_psi_node(parent).is_some())
        })?;
        let containing_mod = context.containing_mod(db)?;
        let anchor = if containing_mod.containing_file(db) == current_scope.containing_file(db) {
            current_scope
        } else {
            // Here, the `context` element is inside a macro expansion
            Self::climb_up_through_macros_while(db, current_scope, |it| ends_its_file(db, it))
        };
        Self::after(db, &SyntaxElement::Node(anchor.syntax(db)))
    }

    /// Goes from `element` up to the macro calls it is expanded from while `condition` holds.
    fn climb_up_through_macros_while(
        db: &RoverDb,
        element: PsiNode<RsNode>,
        mut condition: impl FnMut(&PsiNode<RsNode>) -> bool,
    ) -> PsiNode<RsNode> {
        let mut element = element;
        while condition(&element) {
            let next = match element.find_macro_call_expanded_from_non_recursive(db) {
                Some(AnyRsPossibleMacroCall::MacroCall(call)) => Some(call.psi()),
                Some(AnyRsPossibleMacroCall::MetaItem(meta)) => {
                    meta.owner(db).map(|owner| owner.psi())
                }
                None => None,
            };
            match next {
                Some(next) => element = next,
                None => break,
            }
        }
        element
    }

    pub fn for_trait_or_impl_member(
        db: &RoverDb,
        trait_or_impl: &AnyRsTraitOrImpl,
    ) -> Option<PsiInsertionPlace> {
        let members = trait_or_impl.members(db)?;
        let members = members.syntax_node(db);
        match members.rbrace() {
            Some(rbrace) => Self::before(db, &SyntaxElement::Token(rbrace)),
            None => Self::after_last_child_in(db, members.syntax()),
        }
    }

    fn is_editable_at(
        db: &RoverDb,
        element: &SyntaxElement,
        absolute_offset_in_file: TextSize,
    ) -> bool {
        let Some(psi) = element_psi(element) else {
            return false;
        };
        if !psi.is_expanded_from_macro(db) {
            return PsiModificationUtil::is_writeable_regardless_macros(db, element);
        }
        let Some(RsFileBase::File(file)) = psi.containing_file(db) else {
            return false;
        };
        if !IntentionInMacroUtil::is_mutable_expansion_file(&file) {
            return false;
        }

        let Some(found) = find_macro_call_and_offset_expanded_from_unchecked(
            db,
            &psi,
            absolute_offset_in_file,
            StickTo::Any,
        ) else {
            return false;
        };
        let call = found.call;

        if call.is_expanded_from_macro(db) {
            return false;
        }

        PsiModificationUtil::is_writeable_regardless_macros(db, &call.syntax(db).into())
    }
}

/// The node of `element`, or the parent of a token.
fn element_psi(element: &SyntaxElement) -> Option<PsiNode<RsNode>> {
    let node = match element {
        SyntaxElement::Node(node) => node.clone(),
        SyntaxElement::Token(token) => token.parent()?,
    };
    Some(PsiNode::new(RsNode::from(node)))
}

/// An item that is not an associated item of a trait, an impl or a foreign module.
fn is_free_item(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    if AnyRsItemElement::from_psi_node(element.clone()).is_none() {
        return false;
    }
    match AnyRsAbstractable::from_psi_node(element.clone()) {
        Some(abstractable) => abstractable.owner(db) == RsAbstractableOwner::Free,
        None => true,
    }
}

fn ends_its_file(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    element
        .containing_file(db)
        .is_some_and(|file| file.end_offset() == element.end_offset())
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
