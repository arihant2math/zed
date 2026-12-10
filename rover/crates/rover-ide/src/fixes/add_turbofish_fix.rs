//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddTurbofishFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsExprRsBinaryExprExt;
use rover_core::types::consts::const_::{ArithmeticOp, BinaryOperator};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsCallExpr, RsExpr, RsParenExpr};
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::framework::action::{ActionContext, LocalQuickFix, RsElementBaseIntentionAction};
use crate::framework::editor::Editor;

const TURBOFISH: &str = "::";

/// Turns a comparison chain that was meant to be a call with explicit type arguments,
/// `foo<i32>(x)`, into one: `foo::<i32>(x)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddTurbofishFix;

/// The binary expression to fix and the offset in it to insert `::` at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddTurbofishFixContext {
    pub match_expr: PsiNode<RsBinaryExpr>,
    pub offset: usize,
}

impl AddTurbofishFix {
    /// The fix offered on the chained comparison `binary`, if the comparison looks like a call
    /// with type arguments missing the turbofish. The fix is resolved as if invoked from the
    /// arguments of that call.
    pub fn for_binary(
        db: &RoverDb,
        binary: &PsiNode<RsBinaryExpr>,
    ) -> Option<AddTurbofishQuickFix> {
        let fix = AddTurbofishFix;
        let leafs = fix.bfs_leafs(Some(RsExpr::BinaryExpr(binary.syntax_node(db))));
        let called = fix.right_boundary(&leafs)?;
        let match_expr = fix.resolve_match_expression(db, called.syntax())?;
        let context = fix.guess_context(db, &match_expr)?;
        Some(AddTurbofishQuickFix { context })
    }

    /// The outermost binary expression around `element` whose left operand is not a binary
    /// expression other than a `>>`.
    fn resolve_match_expression(
        &self,
        db: &RoverDb,
        element: &SyntaxNode,
    ) -> Option<PsiNode<RsBinaryExpr>> {
        let base = element.ancestors().skip(1).find_map(RsBinaryExpr::cast)?;
        self.resolve_from_base(db, base)
    }

    /// `base` or the outermost binary expression around it that starts with a comparison chain.
    fn resolve_from_base(&self, db: &RoverDb, base: RsBinaryExpr) -> Option<PsiNode<RsBinaryExpr>> {
        let base_node = base.syntax().clone();
        let outer = || {
            self.resolve_match_expression(db, &base_node)
                .or_else(|| Some(PsiNode::new(base.clone())))
        };
        match base.left() {
            Some(RsExpr::BinaryExpr(left)) => {
                let operator = PsiNode::new(left).operator_type(db);
                if operator == BinaryOperator::Arithmetic(ArithmeticOp::Shr) {
                    outer()
                } else {
                    Some(PsiNode::new(base))
                }
            }
            _ => outer(),
        }
    }

    /// The offset of `child` in `root`.
    fn inner_offset(&self, root: &SyntaxNode, child: &SyntaxNode) -> Option<usize> {
        if child == root {
            return Some(0);
        }
        let parent = child.parent()?;
        let upper = self.inner_offset(root, &parent)?;
        let start_offset_in_parent = child.text_range().start() - parent.text_range().start();
        Some(upper + usize::from(start_offset_in_parent))
    }

    /// Finds the offset after the leftmost operand of `binary` such that the text between it
    /// and the call at the right end parses as type arguments.
    fn guess_context(
        &self,
        db: &RoverDb,
        binary: &PsiNode<RsBinaryExpr>,
    ) -> Option<AddTurbofishFixContext> {
        let binary_node = binary.syntax_node(db);
        let binary_syntax = binary_node.syntax();
        let nodes = self.bfs_leafs(Some(RsExpr::BinaryExpr(binary_node.clone())));
        let called = self.right_boundary(&nodes)?;
        let binary_text = binary_syntax.text();
        let called_len: usize = called.syntax().text_range().len().into();
        let type_list_end_index = binary_text.len() - called_len;

        let turbofish_offset = nodes
            .iter()
            .take_while(|node| node.syntax() != called.syntax())
            .find_map(|node| {
                let node_len = usize::from(node.syntax().text_range().len());
                let offset = self.inner_offset(binary_syntax, node.syntax())? + node_len;
                let type_list_candidate = binary_text.get(offset..type_list_end_index)?;
                self.is_type_argument_list(type_list_candidate)
                    .then_some(offset)
            })?;
        Some(AddTurbofishFixContext {
            match_expr: binary.clone(),
            offset: turbofish_offset,
        })
    }

    /// The rightmost of `nodes` that is a call.
    fn right_boundary<'a>(&self, nodes: &'a [RsExpr]) -> Option<&'a RsExpr> {
        nodes.iter().rev().find(|it| self.is_call_expression(it))
    }

    /// Whether `candidate` parses as the type arguments of a call.
    fn is_type_argument_list(&self, candidate: &str) -> bool {
        self.create::<RsCallExpr>(&format!("something{TURBOFISH}{candidate}()"))
            .is_some()
    }

    /// The operands of the binary expression tree `expr`, from left to right.
    fn bfs_leafs(&self, expr: Option<RsExpr>) -> Vec<RsExpr> {
        match expr {
            Some(RsExpr::BinaryExpr(binary)) => {
                let mut leafs = self.bfs_leafs(binary.left());
                leafs.extend(self.bfs_leafs(binary.right()));
                leafs
            }
            Some(expr) => vec![expr],
            None => Vec::new(),
        }
    }

    /// Whether `expr` is parenthesized or starts with a parenthesized expression.
    fn is_call_expression(&self, expr: &RsExpr) -> bool {
        matches!(expr, RsExpr::ParenExpr(_))
            || expr
                .syntax()
                .first_child_or_token()
                .and_then(|child| child.into_node())
                .is_some_and(|child| RsParenExpr::cast(child).is_some())
    }

    /// The first `T` in `text` as a statement of a function body.
    fn create<T: AstNode>(&self, text: &str) -> Option<T> {
        self.create_from_text(&format!("fn main() {{ {text}; }}"))
    }

    fn create_from_text<T: AstNode>(&self, code: &str) -> Option<T> {
        parse_file_with_origin(code, TreeOrigin::synthetic())
            .syntax_node()
            .descendants()
            .skip(1)
            .find_map(T::cast)
    }
}

impl RsElementBaseIntentionAction for AddTurbofishFix {
    type Ctx = AddTurbofishFixContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.turbofish.operator", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddTurbofishFixContext> {
        let base = element.parent_ancestors().find_map(RsBinaryExpr::cast)?;
        let match_expr = self.resolve_from_base(db, base)?;
        self.guess_context(db, &match_expr)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddTurbofishFixContext) {
        let db = ctx.db;
        let AddTurbofishFixContext { match_expr, offset } = applicable;
        let node = match_expr.syntax(db);
        let expression = node.text();
        let (Some(left), Some(right)) = (expression.get(..offset), expression.get(offset..)) else {
            return;
        };
        let Some(fixed) = self.create::<RsExpr>(&format!("{left}{TURBOFISH}{right}")) else {
            return;
        };
        let mut editor = SyntaxEditor::new(node.clone());
        editor.replace(node, fixed.syntax().clone());
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot add a turbofish operator: {error}");
        }
    }
}

/// [`AddTurbofishFix`] attached to the chained comparison it applies to.
#[derive(Debug, Clone)]
pub struct AddTurbofishQuickFix {
    context: AddTurbofishFixContext,
}

impl LocalQuickFix for AddTurbofishQuickFix {
    fn name(&self) -> String {
        RsElementBaseIntentionAction::text(&AddTurbofishFix)
    }

    fn family_name(&self) -> String {
        AddTurbofishFix.family_name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        AddTurbofishFix.invoke(ctx, self.context.clone());
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;
    use crate::framework::action::find_element_at;

    fn offset_of_fix(text: &str, caret_marker: &str) -> Option<usize> {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let caret = u32::try_from(text.find(caret_marker).unwrap()).unwrap() + 1;
        let token = find_element_at(&root, caret.into()).unwrap();
        let editor = Editor::for_file(&db, file_id).unwrap();
        AddTurbofishFix
            .find_applicable_context(&db, &editor, &token)
            .map(|context| context.offset)
    }

    #[test]
    fn guesses_the_offset_of_the_turbofish() {
        assert_eq!(
            offset_of_fix(r#"fn f() { std::parse<i32>("42"); }"#, "\"42"),
            Some(10)
        );
        assert_eq!(
            offset_of_fix(
                r#"fn f() { something<Option<Option<String>>>("42").unwrap(); }"#,
                "\"42"
            ),
            Some(9)
        );
        assert_eq!(
            offset_of_fix(r#"fn f() { something<Option<i32>>("42") >> 3; }"#, "\"42"),
            Some(9)
        );
        assert_eq!(
            offset_of_fix(
                r#"fn f() { bye() == 3 < something<Option<i32>>("42") > more() >> 2; }"#,
                "\"42"
            ),
            Some(13)
        );
    }

    #[test]
    fn is_not_applicable_to_comparison_chains() {
        assert_eq!(offset_of_fix("fn f() { 1 < 5 > 3; }", "5"), None);
    }
}
