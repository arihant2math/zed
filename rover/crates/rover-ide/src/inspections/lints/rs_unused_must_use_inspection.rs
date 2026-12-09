//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedMustUseInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::presentation::type_rendering::TypeRenderingExt as _;
use rover_core::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsBlockExt as _, RsDocAndAttributeOwnerExt as _, RsNamedElement as _};
use rover_core::psi::hardcoded_proc_macro_properties::KnownProcMacroKind;
use rover_core::psi::proc_macro_attribute::ProcMacroAttribute;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::known_items::KnownItemsRsElementExt as _;
use rover_core::types::extensions::{ExtensionsRsElementExt as _, ExtensionsRsExprExt as _};
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsDotExpr, RsExpr, RsExprStmt, RsFunction, RsLetDecl, RsLitExpr,
};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::annotator::rs_error_annotator::{
    RsErrorAnnotatorRsCallExprExt as _, RsErrorAnnotatorRsMethodCallExt as _,
};
use crate::fixes::add_remaining_arms_fix::{CommittedEdit, commit_syntax_edit, reformat_ranges};
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};
use crate::utils::template::editor_ext::EditorExtExt as _;

fn returns_std_result(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    let known_items = expr.known_items(db);
    match expr.type_(db).kind() {
        TyKind::Adt(adt) => known_items
            .result(db)
            .is_some_and(|result| result == adt.item),
        _ => false,
    }
}

/// Replaces `element` with the expression `text`, returning the range of the replacement in the
/// edited file. The edit is only added to the transaction of `ctx`.
fn replace_with_expression(
    ctx: &mut ActionContext<'_>,
    element: &PsiNode<RsExpr>,
    text: &str,
) -> Option<(FileId, TextRange)> {
    let db = ctx.db;
    let node = element.syntax(db);
    let new_expr = RsPsiFactory::new().create_expression(text);
    let mut editor = SyntaxEditor::new(node.clone());
    editor.replace(node.clone(), new_expr.syntax().clone());
    let file_id = match ctx.transaction.add_syntax_edit(editor) {
        Ok(file_id) => file_id,
        Err(error) => {
            tracing::error!("cannot replace the unused expression: {error}");
            return None;
        }
    };
    let range = TextRange::at(node.text_range().start(), TextSize::of(text));
    Some((file_id, range))
}

/// The node of type `N` covering exactly `range` in the file `file_id`.
fn find_node_at<N: AstNode>(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<N> {
    RsFile::from_file_id(db, file_id)?
        .syntax_node(db)
        .syntax()
        .descendants()
        .filter_map(N::cast)
        .find(|node| node.syntax().text_range() == range)
}

fn find_let_decl_at(db: &RoverDb, file_id: FileId, start: TextSize) -> Option<RsLetDecl> {
    RsFile::from_file_id(db, file_id)?
        .syntax_node(db)
        .syntax()
        .descendants()
        .filter_map(RsLetDecl::cast)
        .find(|decl| decl.syntax().text_range().start() == start)
}

/// Binds the unused value to `_`: `let _ = expr;`.
struct FixAddLetUnderscore {
    anchor: PsiNode<RsExpr>,
}

impl LocalQuickFix for FixAddLetUnderscore {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.FixAddLetUnderscore.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(expr) = self.anchor.try_syntax_node(db) else {
            return;
        };
        let Some(stmt) = expr.syntax().parent() else {
            return;
        };
        let let_decl = RsPsiFactory::new().create_let_declaration("_", Some(&expr), false, None);
        let start = stmt.text_range().start();
        let mut editor = SyntaxEditor::new(stmt.clone());
        editor.replace(stmt, let_decl.syntax().clone());
        let file_id =
            match commit_syntax_edit(ctx, editor).and_then(|CommittedEdit { file_id, inserted }| {
                reformat_ranges(ctx, file_id, &inserted).map(|()| file_id)
            }) {
                Ok(file_id) => file_id,
                Err(error) => {
                    tracing::error!("cannot add `let _ =`: {error}");
                    return;
                }
            };
        if ctx.editor.is_none() {
            return;
        }
        let Some(new_let_decl) = find_let_decl_at(db, file_id, start) else {
            return;
        };
        let Some(pat) = new_let_decl.pat() else {
            return;
        };
        let Some(editor) = ctx.editor() else {
            return;
        };
        let Some(mut tpl) = editor.new_template_builder(db, &PsiNode::new(new_let_decl)) else {
            return;
        };
        tpl.replace_element(db, &PsiNode::new(pat), None);
        tpl.run_inline(db);
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Awaits the unused future: `expr.await`.
struct AddAwaitFix {
    element: PsiNode<RsExpr>,
}

impl LocalQuickFix for AddAwaitFix {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.AddAwaitFix.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let text = format!("{}.await", self.element.text(ctx.db));
        replace_with_expression(ctx, &self.element, &text);
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Unwraps the unused `Result`: `expr.unwrap()`.
struct FixAddUnwrap {
    element: PsiNode<RsExpr>,
}

impl LocalQuickFix for FixAddUnwrap {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.FixAddUnwrap.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let text = format!("{}.unwrap()", self.element.text(ctx.db));
        replace_with_expression(ctx, &self.element, &text);
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Unwraps the unused `Result` with a panic message to fill in:
/// `expr.expect("TODO: panic message")`.
struct FixAddExpect {
    anchor: PsiNode<RsExpr>,
}

impl LocalQuickFix for FixAddExpect {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.FixAddExpect.family.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let text = format!("{}.expect(\"{PANIC_MESSAGE}\")", self.anchor.text(db));
        let Some((file_id, range)) = replace_with_expression(ctx, &self.anchor, &text) else {
            return;
        };
        if ctx.editor.is_none() {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot add `.expect()`: {error}");
            return;
        }
        let Some(new_dot_expr) = find_node_at::<RsDotExpr>(db, file_id, range) else {
            return;
        };
        let Some(string_literal) = new_dot_expr
            .method_call()
            .and_then(|call| call.value_argument_list())
            .and_then(|args| {
                let mut exprs = args.expr_list();
                match (exprs.next(), exprs.next()) {
                    (Some(RsExpr::LitExpr(literal)), None) => Some(literal),
                    _ => None,
                }
            })
        else {
            return;
        };
        let Some(editor) = ctx.editor() else {
            return;
        };
        let Some(mut tpl) = editor.new_template_builder(db, &PsiNode::new(new_dot_expr)) else {
            return;
        };
        let Some(range_without_quotes) = string_literal
            .kind()
            .filter(|kind| matches!(kind.kind, RsLiteralKindKind::String { .. }))
            .and_then(|kind| kind.offsets()?.value)
        else {
            return;
        };
        tpl.replace_element_with_range_within_element(
            db,
            &PsiNode::<RsLitExpr>::new(string_literal),
            range_without_quotes,
            Some(PANIC_MESSAGE),
        );
        tpl.run_inline(db);
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

const PANIC_MESSAGE: &str = "TODO: panic message";

struct InspectionResult {
    description: String,
    fixes: Vec<Box<dyn LocalQuickFix>>,
}

fn inspect_and_propose_fixes(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<InspectionResult> {
    let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
    let context = match expr.syntax_node(db) {
        RsExpr::DotExpr(dot_expr) => dot_expr
            .method_call()
            .and_then(|call| PsiNode::new(call).get_function_call_context(db)),
        RsExpr::CallExpr(call_expr) => PsiNode::new(call_expr).get_function_call_context(db),
        _ => None,
    };
    let function = context.and_then(|context| context.function);
    if is_async_hardcoded_proc_macro(db, function.as_ref()) {
        return None;
    }
    let description = check_type_must_use(db, &expr.type_(db), expr, &mut fixes)
        .or_else(|| check_func_must_use(db, function.as_ref()))?;
    if returns_std_result(db, expr) {
        fixes.push(Box::new(FixAddExpect {
            anchor: expr.clone(),
        }));
        fixes.push(Box::new(FixAddUnwrap {
            element: expr.clone(),
        }));
    }
    fixes.push(Box::new(FixAddLetUnderscore {
        anchor: expr.clone(),
    }));
    Some(InspectionResult { description, fixes })
}

/// `#[tokio::main] async fn main() { ... }` actually doesn't return a `Future`.
fn is_async_hardcoded_proc_macro(db: &RoverDb, function: Option<&PsiNode<RsFunction>>) -> bool {
    let Some(function) = function else {
        return false;
    };
    ProcMacroAttribute::get_hardcoded_proc_macro_attributes(db, function)
        .into_iter()
        .any(|kind| {
            matches!(
                kind,
                KnownProcMacroKind::AsyncMain
                    | KnownProcMacroKind::AsyncTest
                    | KnownProcMacroKind::AsyncBench
            )
        })
}

fn check_func_must_use(db: &RoverDb, function: Option<&PsiNode<RsFunction>>) -> Option<String> {
    let function = function?;
    if !has_must_use_attr(db, &AnyRsItemElement::from(function.clone())) {
        return None;
    }
    let name = function.name(db);
    Some(RsBundle::message(
        "inspection.UnusedMustUse.description.function.attribute",
        &[&name.as_deref().unwrap_or("null")],
    ))
}

/// The description of the problem if a value of type `ty` must be used, adding the fixes
/// specific to the type to `fixes`.
fn check_type_must_use(
    db: &RoverDb,
    ty: &Ty,
    expr: &PsiNode<RsExpr>,
    fixes: &mut Vec<Box<dyn LocalQuickFix>>,
) -> Option<String> {
    let type_text = match ty.kind() {
        TyKind::Adt(adt) => {
            if expr
                .known_items(db)
                .box_(db)
                .is_some_and(|box_| box_ == adt.item)
            {
                let inner = adt.type_arguments.first()?;
                return check_type_must_use(db, inner, expr, fixes);
            }
            let item = AnyRsItemElement::from_psi_node(adt.item.psi())?;
            if !has_must_use_attr(db, &item) {
                return None;
            }
            let future_output = expr.impl_lookup(db).lookup_future_output_ty(ty, true).value;
            if !matches!(future_output.kind(), TyKind::Unknown) {
                fixes.push(Box::new(AddAwaitFix {
                    element: expr.clone(),
                }));
            }
            render_ty(db, ty)
        }
        TyKind::TraitObject(trait_object) => {
            let trait_ = trait_object.base_trait(db)?;
            if !has_must_use_attr(db, &AnyRsItemElement::from(trait_.clone())) {
                return None;
            }
            if expr.known_items(db).future(db) == Some(trait_.clone()) {
                fixes.push(Box::new(AddAwaitFix {
                    element: expr.clone(),
                }));
            }
            format!("dyn {}", trait_.name(db).unwrap_or_default())
        }
        TyKind::Anon(anon) => {
            let trait_ = anon
                .traits
                .iter()
                .map(|bound| &bound.element)
                .find(|trait_| has_must_use_attr(db, &AnyRsItemElement::from((*trait_).clone())))?;
            if expr.known_items(db).future(db).as_ref() == Some(trait_) {
                fixes.push(Box::new(AddAwaitFix {
                    element: expr.clone(),
                }));
            }
            format!("impl {}", trait_.name(db).unwrap_or_default())
        }
        _ => return None,
    };
    Some(RsBundle::message(
        "inspection.UnusedMustUse.description.type.attribute",
        &[&type_text],
    ))
}

fn render_ty(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        false,
        false,
    )
}

fn has_must_use_attr(db: &RoverDb, item: &AnyRsItemElement) -> bool {
    item.find_first_meta_item(db, "must_use").is_some()
}

/// Analogue of rustc's `unused_must_use`. See also [`RsDoubleMustUseInspection`].
///
/// [`RsDoubleMustUseInspection`]: crate::inspections::lints::RsDoubleMustUseInspection
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnusedMustUseInspection;

impl RsUnusedMustUseInspection {
    fn visit_expr_stmt(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsExprStmt>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if let Some(block) = o.parent(db).and_then(|parent| parent.cast::<RsBlock>()) {
            // Ignore if `o` is actually a tail expr
            let tail_expr = block.expanded_stmts_and_tail_expr(db).1.clone();
            let expr = o.syntax_node(db).expr().map(PsiNode::new);
            if expr == tail_expr {
                return;
            }
        }
        let Some(expr) = o.syntax_node(db).expr().map(PsiNode::new) else {
            return;
        };
        if let Some(problem) = inspect_and_propose_fixes(db, &expr) {
            self.register_lint_problem(
                db,
                holder,
                &expr,
                problem.description,
                RsLintHighlightingType::WEAK_WARNING,
                problem.fixes,
            );
        }
    }
}

impl RsLocalInspectionTool for RsUnusedMustUseInspection {
    fn short_name(&self) -> &'static str {
        "RsUnusedMustUse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unused.must.use.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(expr_stmt) = node_of::<RsExprStmt>(element) {
            self.visit_expr_stmt(db, &expr_stmt, holder);
        }
    }
}

impl RsLintInspection for RsUnusedMustUseInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedMustUse)
    }
}
