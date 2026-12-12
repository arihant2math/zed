//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/WrapTypePathPostfixTemplate.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPathType, RsTypeReference};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use smol_str::SmolStr;

use crate::framework::ActionContext;
use crate::framework::editor::{InlineTemplate, TemplateExpression, TemplateSegment};
use crate::template::postfix::utils::replace_and_find_inserted;
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector, RsTypeParentsSelector,
};

/// Wraps a type into `Wrapper<type>` and lets the user complete the wrapper name.
pub struct WrapTypePathPostfixTemplate {
    selector: RsTypeParentsSelector,
}

impl WrapTypePathPostfixTemplate {
    pub fn new() -> WrapTypePathPostfixTemplate {
        WrapTypePathPostfixTemplate {
            selector: RsTypeParentsSelector::new(),
        }
    }
}

impl Default for WrapTypePathPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

impl PostfixTemplateWithExpressionSelector for WrapTypePathPostfixTemplate {
    fn presentable_name(&self) -> &str {
        "wrap"
    }

    fn example(&self) -> &str {
        "$wrapper$<path>"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    /// Replaces the type reference with `Wrapper<type>`, runs a template completing the wrapper
    /// name and, unless the template is cancelled, moves the caret after the closing `>`.
    fn expand_for_choose_expression(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let Some(type_ref) = element.cast::<RsTypeReference>() else {
            return;
        };

        let factory = RsPsiFactory::new();
        let Some(path) = factory.try_create_path(
            &format!("Wrapper<{}>", type_ref.text(db)),
            PathParsingMode::Type,
        ) else {
            return;
        };
        let Some(new_type) = factory.try_create_type(&path.syntax().text().to_string()) else {
            return;
        };
        let Some(inserted) =
            replace_and_find_inserted(ctx, type_ref.syntax(db), new_type.syntax().clone())
                .and_then(RsPathType::cast)
        else {
            return;
        };
        let Some(name) = inserted.path().and_then(|path| path.identifier()) else {
            return;
        };

        let Some(editor) = ctx.editor() else {
            return;
        };
        let template = InlineTemplate {
            range: inserted.syntax().text_range(),
            segments: vec![TemplateSegment {
                range: name.text_range(),
                variable: SmolStr::new_inline("__Variable0"),
                expression: TemplateExpression::Original,
                always_stop_at: true,
            }],
        };
        editor.move_caret_to_offset(inserted.syntax().text_range().start());
        if let Err(error) = editor.run_template(template, Vec::new()) {
            tracing::error!("cannot run the postfix template: {error}");
        }
    }
}
