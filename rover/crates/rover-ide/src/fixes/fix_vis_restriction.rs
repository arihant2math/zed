//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/FixVisRestriction.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsVisRestriction;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds the missing `in` to a visibility restriction: `pub(foo)` becomes `pub(in foo)`.
#[derive(Debug, Clone)]
pub struct FixVisRestriction {
    vis_restriction: PsiNode<RsVisRestriction>,
}

impl FixVisRestriction {
    pub fn new(vis_restriction: PsiNode<RsVisRestriction>) -> FixVisRestriction {
        FixVisRestriction { vis_restriction }
    }
}

impl RsQuickFixBase for FixVisRestriction {
    type Element = PsiNode<RsVisRestriction>;

    fn element(&self) -> &PsiNode<RsVisRestriction> {
        &self.vis_restriction
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.fix.visibility.restriction", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsVisRestriction>) {
        let restriction = element.syntax_node(ctx.db);
        let factory = RsPsiFactory::new();
        let mut editor = SyntaxEditor::new(restriction.syntax().clone());
        let in_keyword = SyntaxElement::from(factory.create_in());
        match restriction.path() {
            Some(path) => editor.insert_all_before(
                path.syntax().clone(),
                vec![in_keyword, factory.create_whitespace(" ").into()],
            ),
            None => editor.append_child(restriction.syntax(), in_keyword),
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot fix the visibility restriction: {error}");
        }
    }
}
