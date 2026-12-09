//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertUFCSToMethodCallIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    PsiElementExt, RsExprExt, RsFunctionExt, RsNamedElement, RsReferenceElement, RsSelfParameterExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsFunction, RsPathExpr};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Converts a call in the universal function call syntax, `Type::foo(&a, b)`, into a method call
/// `a.foo(b)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertUFCSToMethodCallIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertUFCSToMethodCallIntentionContext {
    pub call_expr: PsiNode<RsCallExpr>,
    pub function: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ConvertUFCSToMethodCallIntention {
    type Ctx = ConvertUFCSToMethodCallIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.to.method.call", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ConvertUFCSToMethodCallIntentionContext> {
        let call_expr = PsiNode::new(RsNode::from(element.parent()?))
            .ancestor_or_self_with_stop_at::<PsiNode<RsCallExpr>>(
                db,
                TokenSet::new(&[SyntaxKind::VALUE_ARGUMENT_LIST.raw()]),
            )?;
        let path = call_expr.expr(db)?.cast::<RsPathExpr>()?.path(db)?;
        let function = path
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsFunction>>()?;
        if !function.is_method(db) {
            return None;
        }
        let has_arguments = call_expr
            .syntax_node(db)
            .value_argument_list()?
            .expr_list()
            .next()
            .is_some();
        if !has_arguments {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(call_expr.syntax(db))) {
            return None;
        }

        Some(ConvertUFCSToMethodCallIntentionContext {
            call_expr,
            function,
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertUFCSToMethodCallIntentionContext,
    ) {
        let db = ctx.db;
        let Some(argument_list) = applicable.call_expr.syntax_node(db).value_argument_list() else {
            return;
        };
        let mut arguments = argument_list
            .expr_list()
            .map(|argument| PsiNode::new(argument));
        let Some(self_argument) = arguments.next() else {
            return;
        };
        let rest_arguments: Vec<PsiNode<RsExpr>> = arguments.collect();

        let Some(name) = applicable.function.name(db) else {
            return;
        };
        let Some(method_call) = create_method_call(
            db,
            &applicable.function,
            &self_argument,
            &name,
            &rest_arguments,
        ) else {
            return;
        };
        let call_syntax = applicable.call_expr.syntax(db);
        let mut editor = SyntaxEditor::new(call_syntax.clone());
        editor.replace(call_syntax, method_call);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot convert the call to a method call: {error}");
        }
    }
}

/// The method call `self_argument.name(rest_arguments)`, with the receiver parenthesized if
/// needed. `None` if it cannot be created.
fn create_method_call(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    self_argument: &PsiNode<RsExpr>,
    name: &str,
    rest_arguments: &[PsiNode<RsExpr>],
) -> Option<SyntaxNode> {
    let self_ = normalize_self(db, self_argument, function).syntax_node(db);
    let rest_arguments: Vec<RsExpr> = rest_arguments
        .iter()
        .map(|argument| argument.syntax_node(db))
        .collect();

    let factory = RsPsiFactory::new();
    if let Some(call) = factory.try_create_method_call(&self_, name, &rest_arguments) {
        return Some(call.syntax().clone());
    }

    let parentheses_expr =
        factory.try_create_expression(&format!("({})", self_.syntax().text()))?;
    factory
        .try_create_method_call(&parentheses_expr, name, &rest_arguments)
        .map(|call| call.syntax().clone())
}

/// The receiver of the method call: `self_argument` without the leading `&`/`&mut` if the
/// method takes `self` by reference.
fn normalize_self(
    db: &RoverDb,
    self_argument: &PsiNode<RsExpr>,
    function: &PsiNode<RsFunction>,
) -> PsiNode<RsExpr> {
    let is_ref = function
        .self_parameter(db)
        .is_some_and(|self_parameter| self_parameter.is_ref(db));
    if !is_ref {
        return self_argument.clone();
    }
    self_argument.unwrap_reference(db)
}
