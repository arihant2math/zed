//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/MatchPostfixTemplate.kt

use rover_base::ids::FileId;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::check_match::CheckMatchUtilsRsMatchExprExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlockExpr, RsExpr, RsMatchBody, RsMatchExpr, RsPat, RsPatWild, RsStructLiteral,
};
use rover_syntax::red::SyntaxElement;

use crate::fixes::{AddRemainingArmsFix, AddWildcardArmFix, RsQuickFixBase};
use crate::framework::editor::{
    InlineTemplate, RangeMarker, RangeMarkerId, TemplateExpression, TemplateResult, TemplateSegment,
};
use crate::framework::{ActionContext, Editor};
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector,
    RsExprParentsSelector, reformat_editor_range,
};

/// `match expr { ... }` with the arms needed for exhaustiveness.
pub struct MatchPostfixTemplate {
    selector: RsExprParentsSelector,
}

impl MatchPostfixTemplate {
    pub fn new() -> MatchPostfixTemplate {
        MatchPostfixTemplate {
            selector: RsExprParentsSelector::default(),
        }
    }
}

impl Default for MatchPostfixTemplate {
    fn default() -> Self {
        Self::new()
    }
}

impl PostfixTemplateWithExpressionSelector for MatchPostfixTemplate {
    fn presentable_name(&self) -> &str {
        "match"
    }

    fn example(&self) -> &str {
        "match expr {...}"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    /// Replaces the expression with a `match` built by the processor for its type, normalizes
    /// the arms and lets the user fill the placeholders. Unit tests get the finished template,
    /// like `TemplateManagerImpl.shouldSkipInTests`.
    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        let db = ctx.db;
        let Some(expression) = expression.cast::<RsExpr>() else {
            return;
        };
        let Some(file_id) = expression.file_id() else {
            return;
        };

        let ty = expression.type_(db);
        let processor = get_match_processor(db, &ty, &expression.upcast());
        let Some(match_) = processor.create_match(db, &RsPsiFactory::new(), &expression) else {
            tracing::error!("cannot create a `match` for `{}`", expression.text(db));
            return;
        };

        let match_text = match_.syntax().text();
        let range = TextRange::at(expression.text_range().start(), TextSize::of(&match_text));
        let Some(editor) = ctx.editor() else {
            return;
        };
        if let Err(error) = editor.replace_string(expression.text_range(), &match_text) {
            tracing::error!("cannot replace the expression with a `match`: {error}");
            return;
        }
        let tracked = TrackedRange::new(editor, file_id, range);
        if let Err(error) = reformat_editor_range(editor, range) {
            tracing::error!("cannot reformat the `match` expression: {error}");
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot commit the `match` expression: {error}");
            tracked.dispose(ctx);
            return;
        }

        if let Some(match_expr) = tracked.node::<RsMatchExpr>(ctx) {
            processor.normalize_match(ctx, &match_expr);
        }
        if let Some(match_expr) = tracked.node::<RsMatchExpr>(ctx)
            && let Some(match_body) = match_expr.syntax_node(ctx.db).match_body()
        {
            let to_be_replaced =
                processor.get_elements_to_replace(ctx.db, &PsiNode::new(match_body));
            fill_arms_placeholders(ctx, to_be_replaced, &match_expr);
            if is_unit_test_mode()
                && let Some(editor) = ctx.editor()
            {
                editor.finish_template(TemplateResult::Finished);
            }
        }
        tracked.dispose(ctx);
    }
}

/// A range of the file followed through the edits of the editor, to find the element it
/// covered in the tree committed after the edits.
struct TrackedRange {
    file_id: FileId,
    marker: RangeMarkerId,
}

impl TrackedRange {
    fn new(editor: &mut Editor, file_id: FileId, range: TextRange) -> TrackedRange {
        TrackedRange {
            file_id,
            marker: editor.add_range_marker(RangeMarker::new(range).greedy(true, true)),
        }
    }

    fn node<N: AstNode>(&self, ctx: &mut ActionContext<'_>) -> Option<PsiNode<N>> {
        let db = ctx.db;
        let range = ctx.editor()?.marker_range(self.marker)?;
        let node = match db.rust_syntax(self.file_id)?.covering_element(range) {
            SyntaxElement::Node(node) => node,
            SyntaxElement::Token(token) => token.parent()?,
        };
        node.ancestors()
            .filter(|it| it.text_range() == range)
            .find_map(N::cast)
            .map(PsiNode::new)
    }

    fn dispose(self, ctx: &mut ActionContext<'_>) {
        if let Some(editor) = ctx.editor() {
            editor.dispose_range_marker(self.marker);
        }
    }
}

/// Runs a template over `elements_to_replace`, or moves the caret into the block of the first
/// arm if there is nothing to replace; the caret ends up in that block either way.
fn fill_arms_placeholders(
    ctx: &mut ActionContext<'_>,
    elements_to_replace: Vec<PsiNode<RsNode>>,
    match_: &PsiNode<RsMatchExpr>,
) {
    let db = ctx.db;
    let first_arm_block = match_
        .syntax_node(db)
        .match_body()
        .and_then(|body| body.match_arm_list().next())
        .and_then(|arm| arm.expr());
    let Some(RsExpr::BlockExpr(first_arm_block)) = first_arm_block else {
        return;
    };
    let first_arm_block = PsiNode::new(first_arm_block);
    let Some(editor) = ctx.editor() else {
        return;
    };
    if elements_to_replace.is_empty() {
        move_caret_to_match_arm_block(db, editor, &first_arm_block);
        return;
    }
    let Some(caret_offset) = match_arm_block_caret_offset(db, &first_arm_block) else {
        return;
    };
    let segments = elements_to_replace
        .iter()
        .enumerate()
        .map(|(index, element)| TemplateSegment {
            range: element.text_range(),
            variable: format!("__Variable{index}").into(),
            expression: TemplateExpression::Constant(element.text(db)),
            always_stop_at: true,
        })
        .collect();
    let template = InlineTemplate {
        range: TextRange::empty(caret_offset),
        segments,
    };
    if let Err(error) = editor.run_template(template, Vec::new()) {
        tracing::warn!("failed to run the template over the `match` arms: {error}");
    }
}

fn move_caret_to_match_arm_block(
    db: &RoverDb,
    editor: &mut Editor,
    block_expr: &PsiNode<RsBlockExpr>,
) {
    if let Some(offset) = match_arm_block_caret_offset(db, block_expr) {
        editor.move_caret_to_offset(offset);
    }
}

/// The offset right after the opening brace of the block.
fn match_arm_block_caret_offset(
    db: &RoverDb,
    block_expr: &PsiNode<RsBlockExpr>,
) -> Option<TextSize> {
    let lbrace = block_expr.syntax_node(db).block()?.lbrace()?;
    Some(lbrace.text_range().start() + TextSize::new(1))
}

fn get_match_processor(
    db: &RoverDb,
    ty: &Ty,
    context: &PsiNode<RsNode>,
) -> &'static dyn MatchProcessor {
    match ty.kind() {
        TyKind::Adt(adt)
            if context
                .known_items(db)
                .string(db)
                .is_some_and(|string| string.node_key() == adt.item.node_key()) =>
        {
            &StringMatchProcessor
        }
        TyKind::Reference(reference) if matches!(reference.referenced.kind(), TyKind::Str(_)) => {
            &StrMatchProcessor
        }
        _ => &GenericMatchProcessor,
    }
}

trait MatchProcessor: Sync {
    fn create_match(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        expression: &PsiNode<RsExpr>,
    ) -> Option<RsMatchExpr>;

    fn normalize_match(&self, _ctx: &mut ActionContext<'_>, _match_expr: &PsiNode<RsMatchExpr>) {}

    fn get_elements_to_replace(
        &self,
        _db: &RoverDb,
        _match_body: &PsiNode<RsMatchBody>,
    ) -> Vec<PsiNode<RsNode>> {
        Vec::new()
    }
}

/// `match expr {}` completed with the missing arms, or a wildcard arm if none are missing.
struct GenericMatchProcessor;

impl MatchProcessor for GenericMatchProcessor {
    fn create_match(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        expression: &PsiNode<RsExpr>,
    ) -> Option<RsMatchExpr> {
        let expr_text = if expression.cast::<RsStructLiteral>().is_some() {
            format!("({})", expression.text(db))
        } else {
            expression.text(db)
        };
        create_match_expr(factory, &format!("match {expr_text} {{}}"))
    }

    fn normalize_match(&self, ctx: &mut ActionContext<'_>, match_expr: &PsiNode<RsMatchExpr>) {
        let patterns = match_expr.check_exhaustive(ctx.db).unwrap_or_default();
        if patterns.is_empty() {
            AddWildcardArmFix::new(match_expr.clone()).invoke(ctx, match_expr);
        } else {
            AddRemainingArmsFix::new(match_expr.clone(), patterns).invoke(ctx, match_expr);
        }
    }

    fn get_elements_to_replace(
        &self,
        db: &RoverDb,
        match_body: &PsiNode<RsMatchBody>,
    ) -> Vec<PsiNode<RsNode>> {
        wild_patterns(db, match_body)
    }
}

fn create_match_expr(factory: &RsPsiFactory, text: &str) -> Option<RsMatchExpr> {
    match factory.try_create_expression(text)? {
        RsExpr::MatchExpr(match_expr) => Some(match_expr),
        _ => None,
    }
}

fn wild_patterns(db: &RoverDb, element: &impl PsiElement) -> Vec<PsiNode<RsNode>> {
    element
        .descendants_of_type::<PsiNode<RsPatWild>>(db)
        .iter()
        .map(PsiNode::upcast)
        .collect()
}

/// `match expr { "" => {} _ => {} }` for string slices.
trait StringLikeMatchProcessor: Sync {
    fn expression_to_text(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> String {
        expression.text(db)
    }
}

impl<T: StringLikeMatchProcessor> MatchProcessor for T {
    fn create_match(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        expression: &PsiNode<RsExpr>,
    ) -> Option<RsMatchExpr> {
        let expr_text = self.expression_to_text(db, expression);
        create_match_expr(
            factory,
            &format!("match {expr_text} {{\n\"\" => {{}}\n_ => {{}} }}"),
        )
    }

    /// The `""` pattern of the first arm.
    fn get_elements_to_replace(
        &self,
        db: &RoverDb,
        match_body: &PsiNode<RsMatchBody>,
    ) -> Vec<PsiNode<RsNode>> {
        match match_body.syntax_node(db).match_arm_list().next() {
            Some(arm) => match arm.pat() {
                Some(RsPat::PatConst(pat)) => vec![PsiNode::new(pat).upcast()],
                _ => Vec::new(),
            },
            None => Vec::new(),
        }
    }
}

struct StrMatchProcessor;

impl StringLikeMatchProcessor for StrMatchProcessor {}

/// Matches on `expr.as_str()` for `String`s.
struct StringMatchProcessor;

impl StringLikeMatchProcessor for StringMatchProcessor {
    fn expression_to_text(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> String {
        format!("{}.as_str()", expression.text(db))
    }
}

/// Completes `match` with the missing arms and lets the user fill the wildcard placeholders.
pub fn fill_match_arms(ctx: &mut ActionContext<'_>, match_: &PsiNode<RsMatchExpr>) {
    let tracked = match (match_.file_id(), ctx.editor()) {
        (Some(file_id), Some(editor)) => {
            Some(TrackedRange::new(editor, file_id, match_.text_range()))
        }
        _ => None,
    };
    GenericMatchProcessor.normalize_match(ctx, match_);
    let Some(tracked) = tracked else {
        return;
    };
    if let Some(match_) = tracked.node::<RsMatchExpr>(ctx) {
        let elements_to_replace = wild_patterns(ctx.db, &match_);
        fill_arms_placeholders(ctx, elements_to_replace, &match_);
    }
    tracked.dispose(ctx);
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn match_expr(db: &RoverDb, text: &str) -> (FileId, PsiNode<RsMatchExpr>) {
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let match_expr = root.descendants().find_map(RsMatchExpr::cast).unwrap();
        (file_id, PsiNode::new(match_expr))
    }

    /// Fills the placeholders of the first `match` of `text` and returns the text with the caret
    /// marked by `/*caret*/`.
    fn fill(text: &str, finish_template: bool) -> String {
        let db = RoverDb::new();
        let (file_id, match_) = match_expr(&db, text);
        let mut editor = Editor::new(file_id, text);
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        let elements = wild_patterns(&db, &match_);
        fill_arms_placeholders(&mut ctx, elements, &match_);
        if finish_template {
            editor.finish_template(TemplateResult::Finished);
        }
        let mut result = editor.text().to_owned();
        result.insert_str(usize::from(editor.caret_offset()), "/*caret*/");
        result
    }

    const WILDCARDS: &str =
        "fn f() {\n    match x {\n        A(_, _) => {}\n        _ => {}\n    }\n}";

    #[test]
    fn caret_goes_to_the_first_arm_if_nothing_to_replace() {
        assert_eq!(
            fill("fn f() {\n    match x {\n        A => {}\n    }\n}", false),
            "fn f() {\n    match x {\n        A => {/*caret*/}\n    }\n}"
        );
    }

    #[test]
    fn template_starts_at_the_first_placeholder() {
        assert_eq!(
            fill(WILDCARDS, false),
            "fn f() {\n    match x {\n        A(_/*caret*/, _) => {}\n        _ => {}\n    }\n}"
        );
    }

    #[test]
    fn finished_template_leaves_the_caret_in_the_first_arm() {
        assert_eq!(
            fill(WILDCARDS, true),
            "fn f() {\n    match x {\n        A(_, _) => {/*caret*/}\n        _ => {}\n    }\n}"
        );
    }

    #[test]
    fn string_matches_replace_the_const_pattern() {
        let db = RoverDb::new();
        let (_, match_) = match_expr(&db, "fn f() { match s {} }");
        let scrutinee = PsiNode::new(match_.syntax_node(&db).expr().unwrap());
        let created = StringMatchProcessor
            .create_match(&db, &RsPsiFactory::new(), &scrutinee)
            .unwrap();
        assert_eq!(
            created.syntax().text(),
            "match s.as_str() {\n\"\" => {}\n_ => {} }"
        );
        let body = PsiNode::new(created.match_body().unwrap());
        let elements = StringMatchProcessor.get_elements_to_replace(&db, &body);
        assert_eq!(
            elements.iter().map(|it| it.text(&db)).collect::<Vec<_>>(),
            ["\"\""]
        );
    }

    #[test]
    fn struct_literals_are_parenthesized() {
        let db = RoverDb::new();
        let (_, match_) = match_expr(&db, "fn f() { match x {} S { a: 0 }; }");
        let literal = match_
            .syntax(&db)
            .root()
            .descendants()
            .find_map(RsStructLiteral::cast)
            .unwrap();
        let scrutinee = PsiNode::new(RsExpr::StructLiteral(literal));
        let created = GenericMatchProcessor.create_match(&db, &RsPsiFactory::new(), &scrutinee);
        assert_eq!(created.unwrap().syntax().text(), "match (S { a: 0 }) {}");
    }
}
