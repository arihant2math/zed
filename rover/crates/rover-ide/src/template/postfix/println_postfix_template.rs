//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/PrintlnPostfixTemplate.kt

use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMatchBody};

use crate::framework::ActionContext;
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector, RsExprParentsSelector,
};

/// `println!("{:?}", expr);` (or another printing macro) for expressions implementing `Debug`
/// or `Display` whose value is not ignored.
pub struct PrintlnPostfixTemplate {
    macro_name: String,
    example: String,
    selector: RsExprParentsSelector,
}

impl PrintlnPostfixTemplate {
    pub fn new(macro_name: &str) -> PrintlnPostfixTemplate {
        PrintlnPostfixTemplate {
            macro_name: macro_name.to_owned(),
            example: format!("{macro_name}!(\"{{:?}}\", expr);"),
            selector: RsExprParentsSelector::new(|db, expr| {
                is_not_ignored(db, expr) && (is_debug(db, expr) || is_display(db, expr))
            }),
        }
    }

    /// Adds the macro after the statement containing `element`, or surrounds `element` with a
    /// block if it is the body of a match arm.
    fn add_macro_next_to_element(
        &self,
        ctx: &mut ActionContext<'_>,
        macro_: RsExpr,
        element: &PsiNode<RsNode>,
        psi_factory: &RsPsiFactory,
    ) {
        todo!()
    }

    /// Replaces `original_expression` with a block of the macro followed by the expression.
    fn surround_with_block_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        macro_: RsExpr,
        original_expression: &PsiNode<RsNode>,
        psi_factory: &RsPsiFactory,
    ) {
        todo!()
    }
}

impl Default for PrintlnPostfixTemplate {
    fn default() -> PrintlnPostfixTemplate {
        PrintlnPostfixTemplate::new("println")
    }
}

impl PostfixTemplateWithExpressionSelector for PrintlnPostfixTemplate {
    fn presentable_name(&self) -> &str {
        &self.macro_name
    }

    fn example(&self) -> &str {
        &self.example
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    /// Prints the bound pattern after a `let`, the arm value in a match arm, the operand of a
    /// binary expression after its statement, or wraps the expression otherwise.
    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Fmt {
    None,
    Display,
    Debug,
}

impl Fmt {
    fn text(self) -> &'static str {
        match self {
            Fmt::None => "",
            Fmt::Display => "{}",
            Fmt::Debug => "{:?}",
        }
    }

    /// No format string for non-byte string literals, `{}` for `Display` types, `{:?}` otherwise.
    fn from_expr(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Fmt {
        todo!()
    }
}

struct MacroCreator<'a> {
    psi_factory: &'a RsPsiFactory,
    macro_start: String,
    fmt: Fmt,
}

impl<'a> MacroCreator<'a> {
    fn new(psi_factory: &'a RsPsiFactory, macro_name: &str, fmt: Fmt) -> MacroCreator<'a> {
        MacroCreator {
            psi_factory,
            macro_start: format!("{macro_name}!("),
            fmt,
        }
    }

    fn create_macro(&self, expression_text: &str, add_trailing_semicolon: bool) -> RsExpr {
        todo!()
    }

    /// Replaces `expression` with the macro and returns the end offset of the inserted macro.
    fn replace_with_macro(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsExpr>,
    ) -> Option<TextSize> {
        todo!()
    }
}

/// The nearest ancestor pair `(child, parent)` whose parent is a block or a match arm.
fn closest_container_ancestor(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
) -> Option<(PsiNode<RsNode>, PsiNode<RsNode>)> {
    todo!()
}

fn contains_unit_arm(db: &RoverDb, match_body: &PsiNode<RsMatchBody>) -> bool {
    todo!()
}

/// Whether the value of `expr` is used: it is not bound to `_` and is a statement, a block
/// tail, a match arm body or an operand of a binary expression.
fn is_not_ignored(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn is_debug(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn is_display(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}
