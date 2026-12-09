//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddUnsafeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsFunctionExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsAbstractable, RsAbstractableExt, RsFunctionExt, RsUnsafetyOwner};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlockExpr, RsFunction, RsImplItem};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `unsafe` to the block, function or impl containing an element.
#[derive(Debug, Clone)]
pub struct AddUnsafeFix {
    element: PsiNode<RsNode>,
    text: String,
}

impl AddUnsafeFix {
    fn new(element: PsiNode<RsNode>) -> AddUnsafeFix {
        let item = match element.kind() {
            SyntaxKind::BLOCK_EXPR => "block",
            SyntaxKind::IMPL_ITEM => "impl",
            _ => "function",
        };
        let text = RsBundle::message("intention.name.add.unsafe.to", &[&item]);
        AddUnsafeFix { element, text }
    }

    /// The fix for the innermost block, function or impl containing `element`; `None` if it is
    /// a function that cannot be made unsafe.
    pub fn create(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<AddUnsafeFix> {
        let parent = element.ancestors(db).skip(1).find(|node| {
            matches!(
                node.kind(),
                SyntaxKind::BLOCK_EXPR | SyntaxKind::FUNCTION | SyntaxKind::IMPL_ITEM
            )
        })?;
        if let Some(function) = parent.cast::<RsFunction>()
            && !AddUnsafeFix::is_unsafe_applicable(db, &function)
        {
            return None;
        }
        Some(AddUnsafeFix::new(parent))
    }

    /// Whether `unsafe` can be added to `function`: it is not already unsafe, not `main`, not a
    /// test, and the trait function it implements, if any, is unsafe.
    fn is_unsafe_applicable(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
        if function.is_actually_unsafe(db)
            || function.is_main(db)
            || function.is_test(db)
            || function.is_doctest_injected_main(db)
        {
            return false;
        }
        match function.super_item(db) {
            Some(AnyRsAbstractable::Function(super_fn)) => super_fn.is_unsafe(db),
            _ => true,
        }
    }
}

impl RsQuickFixBase for AddUnsafeFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let anchor: Option<SyntaxElement> = if let Some(block_expr) = element.cast::<RsBlockExpr>()
        {
            block_expr
                .syntax_node(db)
                .block()
                .map(|block| block.syntax().clone().into())
        } else if let Some(function) = element.cast::<RsFunction>() {
            let function = function.syntax_node(db);
            match function.extern_abi() {
                Some(abi) => Some(abi.syntax().clone().into()),
                None => function.fn_().map(Into::into),
            }
        } else if let Some(impl_item) = element.cast::<RsImplItem>() {
            impl_item.syntax_node(db).impl_().map(Into::into)
        } else {
            tracing::error!(
                "cannot add `unsafe` to an element of kind {:?}",
                element.kind()
            );
            return;
        };
        let Some(anchor) = anchor else {
            return;
        };
        let factory = RsPsiFactory::new();
        let mut editor = SyntaxEditor::new(element.syntax(db));
        editor.insert_all_before(
            anchor,
            vec![
                factory.create_unsafe_keyword().into(),
                factory.create_whitespace(" ").into(),
            ],
        );
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add `unsafe`: {error}");
        }
    }
}
