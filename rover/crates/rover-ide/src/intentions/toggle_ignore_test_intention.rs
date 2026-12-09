//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ToggleIgnoreTestIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    RsDocAndAttributeOwnerRsOuterAttributeOwnerExt, RsFunctionExt, RsOuterAttributeOwner,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Adds `#[ignore]` to a test function or removes it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToggleIgnoreTestIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToggleIgnoreTestIntentionContext {
    pub element: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ToggleIgnoreTestIntention {
    type Ctx = ToggleIgnoreTestIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.toggle.ignore.for.tests", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ToggleIgnoreTestIntentionContext> {
        let function = PsiNode::new(RsFunction::cast(element.parent()?)?);
        if !function.is_test(db) {
            return None;
        }
        Some(ToggleIgnoreTestIntentionContext { element: function })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: ToggleIgnoreTestIntentionContext) {
        let db = ctx.db;
        let function = &applicable.element;
        let mut editor = SyntaxEditor::new(function.syntax(db).root());
        match function.find_outer_attr(db, "ignore") {
            None => {
                let anchor = function
                    .find_outer_attr(db, "test")
                    .or_else(|| function.outer_attr_list(db).into_iter().next());
                let Some(anchor) = anchor.map(|attr| attr.syntax(db)) else {
                    return;
                };
                let factory = RsPsiFactory::new();
                let separator = match anchor.next_sibling_or_token() {
                    Some(SyntaxElement::Token(token))
                        if token.kind() == SyntaxKind::WHITE_SPACE.raw() =>
                    {
                        factory.create_whitespace(token.text())
                    }
                    _ => factory.create_newline(),
                };
                editor.insert_all_before(
                    anchor,
                    vec![
                        factory.create_outer_attr("ignore").syntax().clone().into(),
                        separator.into(),
                    ],
                );
            }
            Some(existing_ignore) => {
                let attr = existing_ignore.syntax(db);
                if let Some(SyntaxElement::Token(whitespace)) = attr.next_sibling_or_token()
                    && whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
                {
                    editor.delete(whitespace);
                }
                editor.delete(attr);
            }
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot toggle `#[ignore]`: {error}");
        }
    }
}
