//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RsQuickFixBase.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::macros::rs_expanded_element::{
    RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt,
};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsFunctionOrLambda, AnyRsLabelReferenceOwner, AnyRsMethodOrPath,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::types::ty::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::intentions::util::macros::IntentionInMacroUtil;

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
    let db = ctx.db;
    let Some(syntax) = expanded_element.to_syntax_element(db) else {
        return;
    };
    let Some(enclosing) = enclosing_element(db, &syntax) else {
        return;
    };
    let Some(original_file) = original_file(ctx, &enclosing) else {
        return;
    };
    let offset_in_enclosing = syntax.text_range().start() - enclosing.text_range().start();
    IntentionInMacroUtil::run_action_inside_macro_expansion_copy(
        db,
        ctx.editor.as_deref_mut(),
        &original_file,
        &enclosing,
        |editor_copy, enclosing_copy| {
            let Some(element_copy) =
                counterpart_in_copy(db, enclosing_copy, &syntax, offset_in_enclosing)
                    .and_then(T::Element::from_syntax_element)
            else {
                return false;
            };
            let mut copy_ctx = ActionContext {
                db,
                editor: editor_copy,
                ui: None,
                transaction: PsiTransaction::new(),
            };
            fix.invoke(&mut copy_ctx, &element_copy);
            let editor_modified = copy_ctx
                .editor
                .as_deref()
                .is_some_and(|editor| editor.document().is_modified());
            if editor_modified || copy_ctx.transaction.has_pending_edits() {
                if let Err(err) = copy_ctx.commit() {
                    tracing::error!("failed to commit changes in a macro expansion copy: {err}");
                    return false;
                }
            }
            true
        },
    );
}

/// The closest element containing `element`, standing for it where an element is required.
fn enclosing_element(db: &RoverDb, element: &SyntaxElement) -> Option<AnyRsElement> {
    let node = match element {
        SyntaxElement::Node(node) => node.clone(),
        SyntaxElement::Token(token) => token.parent()?,
    };
    PsiNode::new(RsNode::from(node))
        .ancestors(db)
        .find_map(AnyRsElement::from_psi_node)
}

/// The file the fix is applied in: the file of the editor, or else the file of the macro call
/// `expanded_element` is expanded from.
fn original_file(ctx: &ActionContext<'_>, expanded_element: &AnyRsElement) -> Option<RsFileBase> {
    let db = ctx.db;
    ctx.editor
        .as_deref()
        .and_then(|editor| RsFileBase::from_file_id(db, editor.file_id()))
        .or_else(|| {
            expanded_element
                .macro_call_expanded_from_sequence(db)
                .last()?
                .containing_file(db)
        })
}

/// The element of the copy of the expansion that corresponds to `element`, which is
/// `offset_in_enclosing` after the start of the element `enclosing_copy` is a copy of.
fn counterpart_in_copy(
    db: &RoverDb,
    enclosing_copy: &AnyRsElement,
    element: &SyntaxElement,
    offset_in_enclosing: TextSize,
) -> Option<SyntaxElement> {
    let enclosing = enclosing_copy.syntax(db);
    let range = TextRange::at(
        enclosing.text_range().start() + offset_in_enclosing,
        element.text_range().len(),
    );
    let kind = element.kind();
    let covering = enclosing.covering_element(range);
    match element {
        SyntaxElement::Token(_) => match covering {
            SyntaxElement::Token(token) if token.kind() == kind && token.text_range() == range => {
                Some(SyntaxElement::Token(token))
            }
            _ => None,
        },
        SyntaxElement::Node(_) => {
            let start = match covering {
                SyntaxElement::Node(node) => node,
                SyntaxElement::Token(token) => token.parent()?,
            };
            start
                .ancestors()
                .find(|node| node.kind() == kind && node.text_range() == range)
                .map(SyntaxElement::Node)
        }
    }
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
