//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertFunctionToClosureIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsFunctionExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsLetDecl};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Converts a local function into a closure bound by a `let` declaration.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertFunctionToClosureIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertFunctionToClosureIntentionContext {
    pub target_function: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ConvertFunctionToClosureIntention {
    type Ctx = ConvertFunctionToClosureIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.function.to.closure", &[])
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
    ) -> Option<ConvertFunctionToClosureIntentionContext> {
        let element_psi = PsiNode::new(RsNode::from(element.parent()?));
        let possible_target = element_psi.context_or_self::<PsiNode<RsFunction>>(db)?;

        let target_syntax = possible_target.syntax_node(db);
        let start = target_syntax.fn_()?.text_range().start();
        let end = match possible_target.ret_type(db) {
            Some(ret_type) => ret_type.text_range().end(),
            None => possible_target.value_parameter_list(db)?.text_range().end(),
        };
        if !TextRange::new(start, end).contains(element.text_range().start()) {
            return None;
        }

        // if we found one, we need to check if it's a child of another function, which would
        // mean it's a local function
        possible_target.context_strict::<PsiNode<RsFunction>>(db)?;
        if possible_target.type_parameter_list(db).is_some() {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &target_syntax.syntax().clone().into()) {
            return None;
        }

        Some(ConvertFunctionToClosureIntentionContext {
            target_function: possible_target,
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertFunctionToClosureIntentionContext,
    ) {
        self.do_invoke(ctx, &applicable.target_function)
    }
}

impl ConvertFunctionToClosureIntention {
    /// Replaces `function` with a `let` declaration of an equivalent closure and moves the caret
    /// after it if there is an editor.
    pub fn do_invoke(&self, ctx: &mut ActionContext<'_>, function: &PsiNode<RsFunction>) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let Some(file_id) = function.file_id() else {
            return;
        };

        let parameters_text = function
            .raw_value_parameters(db)
            .iter()
            .map(|parameter| parameter.text(db))
            .collect::<Vec<_>>()
            .join(", ");
        let return_text = function
            .ret_type(db)
            .map(|ret_type| ret_type.text(db))
            .unwrap_or_default();

        let Some(body_text) = function.block(db).map(|block| block.text(db)) else {
            return;
        };

        let lambda =
            factory.create_lambda(&format!("|{parameters_text}| {return_text} {body_text}"));
        let name = function
            .syntax_node(db)
            .identifier()
            .map(|identifier| identifier.text().to_owned())
            .unwrap_or_default();
        let declaration =
            factory.create_let_declaration(&name, Some(&RsExpr::from(lambda)), false, None);

        let function_syntax = function.syntax(db);
        let offset = function_syntax.text_range().start();
        let mut syntax_editor = SyntaxEditor::new(function_syntax.root());
        syntax_editor.replace(function_syntax, declaration.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(syntax_editor) {
            tracing::error!("cannot convert function to closure: {error}");
            return;
        }
        if ctx.editor.is_none() {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot convert function to closure: {error}");
            return;
        }
        let Some(replaced) = find_let_decl(db, file_id, offset) else {
            return;
        };
        let Some(semicolon) = replaced.syntax_node(db).semicolon() else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset_with_context(db, &replaced, semicolon.text_range().end());
        }
    }
}

fn find_let_decl(
    db: &RoverDb,
    file_id: rover_base::ids::FileId,
    offset: TextSize,
) -> Option<PsiNode<RsLetDecl>> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(offset).right_biased()?;
    token
        .parent_ancestors()
        .filter_map(RsLetDecl::cast)
        .find(|decl| decl.syntax().text_range().start() == offset)
        .map(PsiNode::new)
}
