//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ChangeReferenceMutabilityIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::RsRefLikeTypeExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Mutability;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsRefLikeType, RsTypeReference};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Changes the mutability of a reference type, `&T` to `&mut T` or back.
pub trait ChangeReferenceMutabilityIntention: Send + Sync {
    fn new_mutability(&self) -> Mutability;

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ChangeReferenceMutabilityIntentionContext> {
        let ref_type = element.parent_ancestors().find_map(RsRefLikeType::cast)?;
        let ref_type = PsiNode::new(ref_type);
        if !ref_type.is_ref(db) {
            return None;
        }
        let referenced_type = ref_type.syntax_node(db).type_reference()?;

        if ref_type.mutability(db) == self.new_mutability() {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &ref_type.syntax(db).into()) {
            return None;
        }

        Some(ChangeReferenceMutabilityIntentionContext {
            ref_type,
            referenced_type: PsiNode::new(referenced_type),
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ChangeReferenceMutabilityIntentionContext,
    ) {
        let db = ctx.db;
        let mutability = if self.new_mutability().is_mut() {
            "mut "
        } else {
            ""
        };
        let referenced_type = applicable.referenced_type.text(db);
        let Some(RsTypeReference::RefLikeType(new_type)) =
            RsPsiFactory::new().try_create_type(&format!("&{mutability}{referenced_type}"))
        else {
            return;
        };

        let mut editor = SyntaxEditor::new(applicable.ref_type.syntax(db));
        editor.replace(applicable.ref_type.syntax(db), new_type.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change the mutability of a reference: {error}");
        }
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
