//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ChangeReferenceMutabilityIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Mutability;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsRefLikeType, RsTypeReference};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Changes the mutability of a reference type, `&T` to `&mut T` or back.
pub trait ChangeReferenceMutabilityIntention: Send + Sync {
    fn new_mutability(&self) -> Mutability;

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ChangeReferenceMutabilityIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ChangeReferenceMutabilityIntentionContext,
    ) {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChangeReferenceMutabilityIntentionContext {
    pub ref_type: PsiNode<RsRefLikeType>,
    pub referenced_type: PsiNode<RsTypeReference>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SetMutableIntention;

impl ChangeReferenceMutabilityIntention for SetMutableIntention {
    fn new_mutability(&self) -> Mutability {
        Mutability::Mutable
    }
}

impl RsElementBaseIntentionAction for SetMutableIntention {
    type Ctx = ChangeReferenceMutabilityIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.set.reference.mutable", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ChangeReferenceMutabilityIntentionContext> {
        ChangeReferenceMutabilityIntention::find_applicable_context(self, db, editor, element)
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ChangeReferenceMutabilityIntentionContext,
    ) {
        ChangeReferenceMutabilityIntention::invoke(self, ctx, applicable)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SetImmutableIntention;

impl ChangeReferenceMutabilityIntention for SetImmutableIntention {
    fn new_mutability(&self) -> Mutability {
        Mutability::Immutable
    }
}

impl RsElementBaseIntentionAction for SetImmutableIntention {
    type Ctx = ChangeReferenceMutabilityIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.set.reference.immutable", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ChangeReferenceMutabilityIntentionContext> {
        ChangeReferenceMutabilityIntention::find_applicable_context(self, db, editor, element)
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ChangeReferenceMutabilityIntentionContext,
    ) {
        ChangeReferenceMutabilityIntention::invoke(self, ctx, applicable)
    }
}
