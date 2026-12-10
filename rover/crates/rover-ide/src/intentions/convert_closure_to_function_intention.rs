//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertClosureToFunctionIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsLambdaExprExt, RsValueParameterExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{FnSig, Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsExpr, RsFunction, RsLambdaExpr, RsLetDecl, RsPat, RsPatWild, RsPath,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;
use crate::utils::template::EditorExtExt;

/// Converts `let f = |x: i32| x + 1;` into a local function `fn f(x: i32) -> i32 { x + 1 }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertClosureToFunctionIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertClosureToFunctionIntentionContext {
    pub let_decl: PsiNode<RsLetDecl>,
    pub lambda: PsiNode<RsLambdaExpr>,
}

impl RsElementBaseIntentionAction for ConvertClosureToFunctionIntention {
    type Ctx = ConvertClosureToFunctionIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.closure.to.function", &[])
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
    ) -> Option<ConvertClosureToFunctionIntentionContext> {
        let let_decl = element.parent_ancestors().find_map(RsLetDecl::cast)?;
        let RsExpr::LambdaExpr(lambda) = let_decl.expr()? else {
            return None;
        };

        let start = let_decl.let_()?.text_range().start();
        let end = match lambda.ret_type() {
            Some(ret_type) => ret_type.syntax().text_range().end(),
            None => lambda.value_parameter_list()?.syntax().text_range().end(),
        };
        if !TextRange::new(start, end).contains(element.text_range().start()) {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(let_decl.syntax().clone())) {
            return None;
        }

        Some(ConvertClosureToFunctionIntentionContext {
            let_decl: PsiNode::new(let_decl),
            lambda: PsiNode::new(lambda),
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertClosureToFunctionIntentionContext,
    ) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let let_syntax = applicable.let_decl.syntax_node(db);
        let Some(file_id) = applicable.let_decl.file_id() else {
            return;
        };

        let let_binding_name = match let_syntax.pat() {
            Some(RsPat::PatIdent(pat)) => pat
                .pat_binding()
                .and_then(|binding| binding.identifier())
                .map(|identifier| identifier.text().to_owned()),
            _ => None,
        };
        let use_default_name = let_binding_name.is_none();
        let target_function_name = let_binding_name.unwrap_or_else(|| "func".to_owned());

        let Some(lambda_type) = applicable.lambda.cast::<RsExpr>().map(|it| it.type_(db)) else {
            return;
        };
        let Some(fn_sig) = fn_sig(&lambda_type) else {
            return;
        };
        let parameters_text = applicable
            .lambda
            .value_parameters(db)
            .iter()
            .zip(&fn_sig.param_types)
            .map(|(parameter, param_type)| {
                let pat_text = parameter.pat_text(db);
                let pat_text = pat_text.as_deref().unwrap_or("_");
                format!(
                    "{pat_text}: {}",
                    param_type.render_insertion_safe_default(db)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");

        let lambda_syntax = applicable.lambda.syntax_node(db);
        let lambda_ret_ty = &fn_sig.ret_type;
        let return_text = if let Some(ret_type) = lambda_syntax.ret_type() {
            ret_type.syntax().text()
        } else if !lambda_ret_ty.is_unknown() && !lambda_ret_ty.is_unit() {
            format!("-> {}", lambda_ret_ty.render_insertion_safe_default(db))
        } else {
            String::new()
        };

        let Some(lambda_expr) = lambda_syntax.expr() else {
            return;
        };
        let body = match &lambda_expr {
            RsExpr::BlockExpr(_) => lambda_expr.syntax().text(),
            _ => format!("{{ {} }}", lambda_expr.syntax().text()),
        };

        let signature = format!("fn {target_function_name}({parameters_text})");
        let function = factory.create_function(&if return_text.is_empty() {
            format!("{signature} {body}")
        } else {
            format!("{signature} {return_text} {body}")
        });
        let offset = let_syntax.syntax().text_range().start();
        let mut syntax_editor = SyntaxEditor::new(let_syntax.syntax().root());
        syntax_editor.replace(let_syntax.syntax().clone(), function.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(syntax_editor) {
            tracing::error!("cannot convert closure to function: {error}");
            return;
        }
        if ctx.editor.is_none() {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot convert closure to function: {error}");
            return;
        }
        let Some(replaced) = find_function(db, file_id, offset) else {
            return;
        };

        let placeholders = Self::find_placeholders(db, &replaced);
        let Some(editor) = ctx.editor() else {
            return;
        };
        if !use_default_name && placeholders.is_empty() {
            editor.move_caret_to_offset_with_context(db, &replaced, replaced.text_range().end());
            return;
        }

        // in case we auto-generated a function name, we encourage the user to change it by
        // running a template on the replacement
        let identifier_range = use_default_name
            .then(|| replaced.syntax_node(db).identifier())
            .flatten()
            .map(|identifier| identifier.text_range() - replaced.text_range().start());
        let Some(mut template) = editor.new_template_builder(db, &replaced) else {
            return;
        };
        if let Some(range) = identifier_range {
            template.replace_element_with_range_within_element(db, &replaced, range, None);
        }
        for placeholder in placeholders {
            if let SyntaxElement::Node(node) = placeholder {
                template.replace_element(db, &PsiNode::new(RsNode::from(node)), None);
            }
        }
        template.run_inline(db);
    }
}

fn fn_sig(ty: &Ty) -> Option<&FnSig> {
    match ty.kind() {
        TyKind::FunctionDef(it) => Some(&it.fn_sig),
        TyKind::FunctionPointer(it) => Some(&it.fn_sig),
        TyKind::Closure(it) => Some(&it.fn_sig),
        _ => None,
    }
}

fn find_function(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<PsiNode<RsFunction>> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(offset).right_biased()?;
    token
        .parent_ancestors()
        .filter_map(RsFunction::cast)
        .find(|function| function.syntax().text_range().start() == offset)
        .map(PsiNode::new)
}

impl ConvertClosureToFunctionIntention {
    /// The `_` patterns and `_` types in the parameters of `replaced` the user should fill in.
    fn find_placeholders(db: &RoverDb, replaced: &PsiNode<RsFunction>) -> Vec<SyntaxElement> {
        let Some(parameters) = replaced.value_parameter_list(db) else {
            return Vec::new();
        };
        let descendants = parameters.syntax(db).descendants().collect::<Vec<_>>();
        let wildcard_pats = descendants
            .iter()
            .filter(|node| RsPatWild::cast((*node).clone()).is_some());
        let wildcard_paths = descendants.iter().filter(|node| {
            RsPath::cast((*node).clone())
                .and_then(|path| path.path())
                .is_some_and(|qualifier| qualifier.syntax().text() == "_")
        });
        wildcard_pats
            .chain(wildcard_paths)
            .cloned()
            .map(SyntaxElement::Node)
            .collect()
    }
}
