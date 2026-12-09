//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToSizedTypeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsTypeReference;

use crate::fixes::convert_to_ty_fix::replace_node;
use crate::fixes::rs_quick_fix_base::{RsQuickFixBase, delegate_rs_quick_fix};
use crate::framework::action::ActionContext;

/// How [`ConvertToSizedTypeFix`] makes a type sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConvertToSizedTypeKind {
    /// `T` becomes `&T`.
    Reference,
    /// `T` becomes `Box<T>`.
    Box,
}

/// Replaces an unsized type with a sized type pointing to it.
#[derive(Debug, Clone)]
pub struct ConvertToSizedTypeFix {
    element: PsiNode<RsNode>,
    kind: ConvertToSizedTypeKind,
}

impl ConvertToSizedTypeFix {
    pub fn new(element: PsiNode<RsNode>, kind: ConvertToSizedTypeKind) -> ConvertToSizedTypeFix {
        ConvertToSizedTypeFix { element, kind }
    }

    fn new_type_reference(
        &self,
        factory: &RsPsiFactory,
        type_reference: &RsTypeReference,
    ) -> RsTypeReference {
        let text = type_reference.syntax().text();
        match self.kind {
            ConvertToSizedTypeKind::Reference => factory.create_type(&format!("&{text}")),
            ConvertToSizedTypeKind::Box => factory.create_type(&format!("Box<{text}>")),
        }
    }
}

impl RsQuickFixBase for ConvertToSizedTypeFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.convert.to.sized.type", &[])
    }

    fn text(&self) -> String {
        match self.kind {
            ConvertToSizedTypeKind::Reference => {
                RsBundle::message("intention.name.convert.to.reference", &[])
            }
            ConvertToSizedTypeKind::Box => RsBundle::message("intention.name.convert.to.box", &[]),
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let Some(type_reference) = element.cast::<RsTypeReference>() else {
            return;
        };
        let type_reference = type_reference.syntax_node(db);
        let new_type_reference = self.new_type_reference(&RsPsiFactory::new(), &type_reference);
        replace_node(
            ctx,
            type_reference.syntax().clone(),
            new_type_reference.syntax().clone(),
        );
    }
}

/// Replaces an unsized type `T` with `&T`.
#[derive(Debug, Clone)]
pub struct ConvertToReferenceFix(ConvertToSizedTypeFix);

impl ConvertToReferenceFix {
    pub fn new(element: PsiNode<RsNode>) -> ConvertToReferenceFix {
        ConvertToReferenceFix(ConvertToSizedTypeFix::new(
            element,
            ConvertToSizedTypeKind::Reference,
        ))
    }
}

delegate_rs_quick_fix!(ConvertToReferenceFix => 0: ConvertToSizedTypeFix);

/// Replaces an unsized type `T` with `Box<T>`.
#[derive(Debug, Clone)]
pub struct ConvertToBoxFix(ConvertToSizedTypeFix);

impl ConvertToBoxFix {
    pub fn new(element: PsiNode<RsNode>) -> ConvertToBoxFix {
        ConvertToBoxFix(ConvertToSizedTypeFix::new(
            element,
            ConvertToSizedTypeKind::Box,
        ))
    }
}

delegate_rs_quick_fix!(ConvertToBoxFix => 0: ConvertToSizedTypeFix);
