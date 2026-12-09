//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RsQuickFixBase.kt

use rover_core::macros::rs_expanded_element::{
    RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt,
};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsFunctionOrLambda, AnyRsLabelReferenceOwner, AnyRsMethodOrPath,
};
use rover_core::types::ty::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// The element a quick fix is created for: a typed PSI handle or, for fixes of tokens, a
/// syntax element.
pub trait QuickFixElement: Clone + Send + Sync + 'static {
    /// The syntax of the element, loading its syntax tree if needed.
    fn to_syntax_element(&self, db: &RoverDb) -> Option<SyntaxElement>;

    /// The element `syntax` is, if it is of the right kind.
    fn from_syntax_element(syntax: SyntaxElement) -> Option<Self>;

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool;
}

impl<N: AstNode + Clone + Send + Sync + 'static> QuickFixElement for PsiNode<N> {
    fn to_syntax_element(&self, db: &RoverDb) -> Option<SyntaxElement> {
        self.try_syntax(db).map(SyntaxElement::Node)
    }

    fn from_syntax_element(syntax: SyntaxElement) -> Option<PsiNode<N>> {
        match syntax {
            SyntaxElement::Node(node) => N::cast(node).map(PsiNode::new),
            SyntaxElement::Token(_) => None,
        }
    }

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
        RsExpandedElementPsiElementExt::is_expanded_from_macro(self, db)
    }
}

impl QuickFixElement for SyntaxElement {
    fn to_syntax_element(&self, _db: &RoverDb) -> Option<SyntaxElement> {
        Some(self.clone())
    }

    fn from_syntax_element(syntax: SyntaxElement) -> Option<SyntaxElement> {
        Some(syntax)
    }

    fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
        match self {
            SyntaxElement::Node(node) => RsExpandedElementPsiElementExt::is_expanded_from_macro(
                &PsiNode::new(RsNode::from(node.clone())),
                db,
            ),
            SyntaxElement::Token(token) => {
                RsExpandedElementSyntaxTokenExt::is_expanded_from_macro(token, db)
            }
        }
    }
}

macro_rules! psi_quick_fix_element {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl QuickFixElement for $ty {
                fn to_syntax_element(&self, db: &RoverDb) -> Option<SyntaxElement> {
                    self.psi().try_syntax(db).map(SyntaxElement::Node)
                }

                fn from_syntax_element(syntax: SyntaxElement) -> Option<$ty> {
                    match syntax {
                        SyntaxElement::Node(node) => {
                            <$ty>::from_psi_node(PsiNode::new(RsNode::from(node)))
                        }
                        SyntaxElement::Token(_) => None,
                    }
                }

                fn is_expanded_from_macro(&self, db: &RoverDb) -> bool {
                    RsExpandedElementPsiElementExt::is_expanded_from_macro(self, db)
                }
            }
        )+
    };
}

psi_quick_fix_element!(
    AnyRsElement,
    AnyRsNamedElement,
    AnyRsAbstractable,
    AnyRsFunctionOrLambda,
    AnyRsLabelReferenceOwner,
    AnyRsMethodOrPath,
    AnyRsStructOrEnumItemElement,
);

/// A base for quick fixes, IntelliJ-Rust's `RsQuickFixBase<E>`.
///
/// The fix is created for [`RsQuickFixBase::element`]. When that element is expanded from a
/// macro, the fix is applied to the corresponding element of a mutable copy of the expansion
/// and the changes are mapped back to the macro call.
pub trait RsQuickFixBase: Send + Sync {
    type Element: QuickFixElement;

    /// The element the fix was created for.
    fn element(&self) -> &Self::Element;

    fn family_name(&self) -> String;

    fn text(&self) -> String;

    fn starts_in_write_action(&self) -> bool {
        true
    }

    fn available_in_batch_mode(&self) -> bool {
        true
    }

    /// Applies the fix to `element`: the element the fix was created for, or its counterpart in
    /// the copy of the macro expansion the element comes from.
    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &Self::Element);
}

impl<T: RsQuickFixBase> LocalQuickFix for T {
    fn name(&self) -> String {
        self.text()
    }

    fn family_name(&self) -> String {
        RsQuickFixBase::family_name(self)
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let element = self.element();
        if element.is_expanded_from_macro(ctx.db) {
            invoke_inside_macro_expansion(self, ctx, element);
        } else {
            self.invoke(ctx, element);
        }
    }

    fn starts_in_write_action(&self) -> bool {
        RsQuickFixBase::starts_in_write_action(self)
    }

    fn available_in_batch_mode(&self) -> bool {
        RsQuickFixBase::available_in_batch_mode(self)
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Applies `fix` to the counterpart of `expanded_element` in a mutable copy of its macro
/// expansion and maps the changes back to the macro call body.
fn invoke_inside_macro_expansion<T: RsQuickFixBase + ?Sized>(
    fix: &T,
    ctx: &mut ActionContext<'_>,
    expanded_element: &T::Element,
) {
    todo!()
}

/// Implements [`RsQuickFixBase`] for a wrapper of another fix by delegating to the wrapped fix,
/// the way IntelliJ-Rust's fixes inherit from a configured base class.
macro_rules! delegate_rs_quick_fix {
    ($ty:ty => $field:tt: $inner:ty) => {
        impl $crate::fixes::rs_quick_fix_base::RsQuickFixBase for $ty {
            type Element = <$inner as $crate::fixes::rs_quick_fix_base::RsQuickFixBase>::Element;

            fn element(&self) -> &Self::Element {
                $crate::fixes::rs_quick_fix_base::RsQuickFixBase::element(&self.$field)
            }

            fn family_name(&self) -> String {
                $crate::fixes::rs_quick_fix_base::RsQuickFixBase::family_name(&self.$field)
            }

            fn text(&self) -> String {
                $crate::fixes::rs_quick_fix_base::RsQuickFixBase::text(&self.$field)
            }

            fn starts_in_write_action(&self) -> bool {
                $crate::fixes::rs_quick_fix_base::RsQuickFixBase::starts_in_write_action(
                    &self.$field,
                )
            }

            fn available_in_batch_mode(&self) -> bool {
                $crate::fixes::rs_quick_fix_base::RsQuickFixBase::available_in_batch_mode(
                    &self.$field,
                )
            }

            fn invoke(
                &self,
                ctx: &mut $crate::framework::action::ActionContext<'_>,
                element: &Self::Element,
            ) {
                $crate::fixes::rs_quick_fix_base::RsQuickFixBase::invoke(&self.$field, ctx, element)
            }
        }
    };
}

pub(crate) use delegate_rs_quick_fix;
