//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/MakeAsyncFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::ext::{AnyRsFunctionOrLambda, RsFunctionOrLambdaExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Makes a function or a closure `async`.
#[derive(Debug, Clone)]
pub struct MakeAsyncFix {
    function: AnyRsFunctionOrLambda,
    is_function: bool,
}

impl MakeAsyncFix {
    pub fn new(function: AnyRsFunctionOrLambda) -> MakeAsyncFix {
        let is_function = matches!(function, AnyRsFunctionOrLambda::Function(_));
        MakeAsyncFix {
            function,
            is_function,
        }
    }
}

impl RsQuickFixBase for MakeAsyncFix {
    type Element = AnyRsFunctionOrLambda;

    fn element(&self) -> &AnyRsFunctionOrLambda {
        &self.function
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.make.async", &[])
    }

    fn text(&self) -> String {
        let item = if self.is_function {
            RsBundle::message("intention.name.function", &[])
        } else {
            RsBundle::message("intention.name.lambda", &[])
        };
        RsBundle::message("intention.name.make.async", &[&item])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsFunctionOrLambda) {
        let db = ctx.db;
        if element.is_async(db) {
            return;
        }
        let (parent, anchor): (_, Option<SyntaxElement>) = match element {
            AnyRsFunctionOrLambda::Function(function) => {
                let node = function.syntax_node(db);
                let anchor = node
                    .unsafe_()
                    .map(SyntaxElement::from)
                    .or_else(|| {
                        node.extern_abi()
                            .map(|abi| SyntaxElement::from(abi.syntax().clone()))
                    })
                    .or_else(|| node.fn_().map(SyntaxElement::from));
                (node.syntax().clone(), anchor)
            }
            AnyRsFunctionOrLambda::LambdaExpr(lambda) => {
                let node = lambda.syntax_node(db);
                let anchor = node.move_().map(SyntaxElement::from).or_else(|| {
                    node.value_parameter_list()
                        .map(|list| SyntaxElement::from(list.syntax().clone()))
                });
                (node.syntax().clone(), anchor)
            }
        };

        let factory = RsPsiFactory::new();
        let async_keyword = SyntaxElement::from(factory.create_async_keyword());
        let mut editor = SyntaxEditor::new(parent.clone());
        match anchor {
            Some(anchor) => editor.insert_all_before(
                anchor,
                vec![async_keyword, factory.create_whitespace(" ").into()],
            ),
            None => editor.append_child(&parent, async_keyword),
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot make the element async: {error}");
        }
    }
}
