//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsThreadRngGenInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsElementExt, RsReferenceElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::{KnownItems, KnownItemsRsElementExt, Namespaces};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCallExpr, RsDotExpr, RsExpr, RsFunction};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Suggests replacing `thread_rng().gen()` with `random()` of the `rand` crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsThreadRngGenInspection;

impl RsLocalInspectionTool for RsThreadRngGenInspection {
    fn short_name(&self) -> &'static str {
        "RsThreadRngGen"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.thread.rng.gen.can.be.replaced.with.random",
            &[],
        )
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(dot_expr) = element
            .as_node()
            .and_then(|node| RsDotExpr::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        let dot = dot_expr.syntax_node(db);
        let Some(RsExpr::CallExpr(left)) = dot.expr() else {
            return;
        };
        let Some(RsExpr::PathExpr(function_path)) = left.expr() else {
            return;
        };
        let function = function_path
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db));
        let known_items = dot_expr.known_items(db);
        let Some(function) = function else {
            return;
        };
        if thread_rng(db, &known_items).is_none_or(|it| !is_function(&function, &it)) {
            return;
        }
        let Some(method_call) = dot.method_call().map(PsiNode::new) else {
            return;
        };
        let method = method_call
            .reference(db)
            .and_then(|reference| reference.resolve(db));
        let Some(method) = method else {
            return;
        };
        if gen_(db, &known_items).is_none_or(|it| !is_function(&method, &it)) {
            return;
        }
        let type_argument = method_call
            .syntax_node(db)
            .type_argument_list()
            .map(|list| list.syntax().text().to_string())
            .unwrap_or_default();
        let random_resolved_incorrectly =
            match dot_expr.find_in_scope(db, "random", Namespaces::VALUES) {
                None => false,
                Some(resolved) => {
                    random(db, &known_items).is_none_or(|it| !is_function(&resolved, &it))
                }
            };
        self.holder.register_problem(
            db,
            &dot_expr,
            RsBundle::message(
                "inspection.message.can.be.replaced.with.random",
                &[&type_argument],
            ),
            vec![Box::new(ReplaceWithRandomCall::new(
                dot_expr.clone(),
                type_argument,
                random_resolved_incorrectly,
            ))],
        );
    }
}

/// Replaces `thread_rng().gen::<T>()` with `random::<T>()`, importing `rand::random` unless
/// another `random` is in scope, in which case the path is qualified.
struct ReplaceWithRandomCall {
    element: PsiNode<RsDotExpr>,
    type_argument: String,
    needs_qualified_name: bool,
    random: &'static str,
    text: String,
}

impl ReplaceWithRandomCall {
    fn new(
        element: PsiNode<RsDotExpr>,
        type_argument: String,
        needs_qualified_name: bool,
    ) -> ReplaceWithRandomCall {
        let random = if needs_qualified_name {
            "rand::random"
        } else {
            "random"
        };
        let text = RsBundle::message(
            "intention.name.replace.with2",
            &[&format!("{random}{type_argument}()")],
        );
        ReplaceWithRandomCall {
            element,
            type_argument,
            needs_qualified_name,
            random,
            text,
        }
    }
}

impl RsQuickFixBase for ReplaceWithRandomCall {
    type Element = PsiNode<RsDotExpr>;

    fn element(&self) -> &PsiNode<RsDotExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text.clone()
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsDotExpr>) {
        let db = ctx.db;
        let call_text = format!("{}{}()", self.random, self.type_argument);
        let Some(random_call) = RsPsiFactory::new().try_create_expression(&call_text) else {
            tracing::warn!("cannot create an expression from `{call_text}`");
            return;
        };
        let Some(node) = element.try_syntax(db) else {
            return;
        };
        let random_fn = random(db, &element.known_items(db));
        let start = node.text_range().start();
        let Some(file_id) = node.root().file_id() else {
            return;
        };
        let mut editor = SyntaxEditor::new(node.clone());
        editor.replace(node, random_call.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace with `{call_text}`: {error}");
            return;
        }
        if self.needs_qualified_name {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot replace with `{call_text}`: {error}");
            return;
        }
        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let range = TextRange::at(start, TextSize::of(call_text.as_str()));
        let Some(new_call) = find_call_expr(&root, range).map(PsiNode::new) else {
            return;
        };
        let resolves = match new_call.syntax_node(db).expr() {
            Some(RsExpr::PathExpr(path_expr)) => path_expr
                .path()
                .map(PsiNode::new)
                .and_then(|path| path.reference(db))
                .and_then(|reference| reference.resolve(db))
                .is_some(),
            _ => return,
        };
        if resolves {
            return;
        }
        let Some(random_fn) = random_fn else {
            return;
        };
        let mut candidates = Vec::new();
        RsImportHelper::import_element(
            db,
            &new_call,
            AnyRsQualifiedNamedElement::from(random_fn),
            &mut |candidate| candidates.push(candidate.clone()),
        );
        if candidates.is_empty() {
            return;
        }
        let mut editor = SyntaxEditor::new(root);
        for candidate in candidates {
            candidate.import(db, &mut editor, &new_call);
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot import `rand::random`: {error}");
        }
    }
}

/// The call expression of `root` spanning exactly `range`.
fn find_call_expr(root: &SyntaxNode, range: TextRange) -> Option<RsCallExpr> {
    let mut node = match root.covering_element(range) {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };
    loop {
        if node.kind() == SyntaxKind::CALL_EXPR.raw() && node.text_range() == range {
            return RsCallExpr::cast(node);
        }
        node = node.parent()?;
    }
}

fn is_function(element: &AnyRsElement, function: &PsiNode<RsFunction>) -> bool {
    element
        .cast::<PsiNode<RsFunction>>()
        .is_some_and(|it| it == *function)
}

fn thread_rng(db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsFunction>> {
    items.find_item(db, "rand::rngs::thread::thread_rng", false)
}

fn gen_(db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsFunction>> {
    items.find_item(db, "rand::rng::Rng::gen", false)
}

fn random(db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsFunction>> {
    items.find_item(db, "rand::random", false)
}
