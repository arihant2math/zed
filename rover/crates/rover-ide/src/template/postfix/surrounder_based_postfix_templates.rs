//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/surrounderBasedPostfixTemplates.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::utils::RsBooleanExpUtilsPsiElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::editor::ErrorHint;
use crate::framework::{ActionContext, Surrounder};
use crate::surround_with::expression::{
    RsExpressionSurrounderBase, RsWithIfExpSurrounder, RsWithParenthesesSurrounder,
    RsWithWhileExpSurrounder,
};
use crate::template::postfix::utils::{RsPostfixTemplatePsiInfo, replace_and_find_inserted};
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplatePsiInfo,
    PostfixTemplateWithExpressionSelector, RsExprParentsSelector, UtilsExt,
};

/// A postfix template that surrounds the element using a "Surround With" surrounder,
/// IntelliJ's `SurroundPostfixTemplateBase`.
pub trait SurroundPostfixTemplateBase: PostfixTemplateWithExpressionSelector {
    type Surrounder: RsExpressionSurrounderBase;

    fn psi_info(&self) -> &dyn PostfixTemplatePsiInfo;

    fn get_surrounder(&self) -> Self::Surrounder;

    fn get_head(&self) -> &str {
        ""
    }

    fn get_tail(&self) -> &str {
        ""
    }

    /// The expression to surround: `expression` itself when there is no head and tail, a new
    /// expression created by [`Self::create_new`] otherwise.
    fn get_wrapped_expression(&self, db: &RoverDb, expression: &PsiNode<RsNode>) -> RsExpr {
        if self.get_head().is_empty() && self.get_tail().is_empty() {
            return RsExpr::cast(expression.syntax(db))
                .expect("invariant: the selector yields expressions");
        }
        self.create_new(db, expression)
    }

    fn create_new(&self, db: &RoverDb, expression: &PsiNode<RsNode>) -> RsExpr {
        self.psi_info()
            .create_expression(db, expression, self.get_head(), self.get_tail())
    }

    /// Replaces `expression` with its wrapped expression and returns the replacement.
    fn get_replaced_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) -> Option<PsiNode<RsNode>> {
        let db = ctx.db;
        let wrapped = self.get_wrapped_expression(db, expression);
        let old = expression.syntax(db);
        if *wrapped.syntax() == old {
            return Some(expression.clone());
        }
        replace_and_find_inserted(ctx, old, wrapped.syntax().clone())
            .map(|node| PsiNode::new(RsNode::from(node)))
    }

    /// Surrounds the replaced expression and moves the caret to the start of the range the
    /// surrounder returns.
    fn expand_surround(&self, ctx: &mut ActionContext<'_>, expression: &PsiNode<RsNode>) {
        let Some(replaced) = self.get_replaced_expression(ctx, expression) else {
            return;
        };
        let db = ctx.db;
        let elements = [SyntaxElement::Node(replaced.syntax(db))];
        let surrounder = self.get_surrounder();
        let range = if Surrounder::is_applicable(&surrounder, db, &elements) {
            Surrounder::surround_elements(&surrounder, ctx, &elements)
        } else {
            if let Some(editor) = ctx.editor() {
                editor.add_error_hint(ErrorHint {
                    text: "Can't expand postfix template".to_owned(),
                    position: None,
                });
            }
            None
        };
        if let Some(range) = range
            && let Some(editor) = ctx.editor()
        {
            editor.move_caret_to_offset(range.start());
        }
    }
}

fn bool_expr_selector() -> RsExprParentsSelector {
    RsExprParentsSelector::new(|db, expr| expr.is_bool(db))
}

macro_rules! surround_postfix_template {
    ($name:ident, $key:literal, $example:literal, $selector:expr) => {
        impl $name {
            pub fn new() -> $name {
                $name {
                    selector: $selector,
                }
            }
        }

        impl Default for $name {
            fn default() -> $name {
                $name::new()
            }
        }

        impl PostfixTemplateWithExpressionSelector for $name {
            fn presentable_name(&self) -> &str {
                $key
            }

            fn example(&self) -> &str {
                $example
            }

            fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
                &self.selector
            }

            fn expand_for_choose_expression(
                &self,
                ctx: &mut ActionContext<'_>,
                expression: &PsiNode<RsNode>,
            ) {
                self.expand_surround(ctx, expression);
            }
        }
    };
}

pub struct IfExpressionPostfixTemplate {
    selector: RsExprParentsSelector,
}

surround_postfix_template!(
    IfExpressionPostfixTemplate,
    "if",
    "if exp {}",
    bool_expr_selector()
);

impl SurroundPostfixTemplateBase for IfExpressionPostfixTemplate {
    type Surrounder = RsWithIfExpSurrounder;

    fn psi_info(&self) -> &dyn PostfixTemplatePsiInfo {
        &RsPostfixTemplatePsiInfo
    }

    fn get_surrounder(&self) -> RsWithIfExpSurrounder {
        RsWithIfExpSurrounder
    }
}

pub struct ElseExpressionPostfixTemplate {
    selector: RsExprParentsSelector,
}

surround_postfix_template!(
    ElseExpressionPostfixTemplate,
    "else",
    "if !exp {}",
    bool_expr_selector()
);

impl SurroundPostfixTemplateBase for ElseExpressionPostfixTemplate {
    type Surrounder = RsWithIfExpSurrounder;

    fn psi_info(&self) -> &dyn PostfixTemplatePsiInfo {
        &RsPostfixTemplatePsiInfo
    }

    fn get_surrounder(&self) -> RsWithIfExpSurrounder {
        RsWithIfExpSurrounder
    }

    fn get_wrapped_expression(&self, db: &RoverDb, expression: &PsiNode<RsNode>) -> RsExpr {
        expression.negate(db)
    }
}

pub struct WhileExpressionPostfixTemplate {
    selector: RsExprParentsSelector,
}

surround_postfix_template!(
    WhileExpressionPostfixTemplate,
    "while",
    "while exp {}",
    bool_expr_selector()
);

impl SurroundPostfixTemplateBase for WhileExpressionPostfixTemplate {
    type Surrounder = RsWithWhileExpSurrounder;

    fn psi_info(&self) -> &dyn PostfixTemplatePsiInfo {
        &RsPostfixTemplatePsiInfo
    }

    fn get_surrounder(&self) -> RsWithWhileExpSurrounder {
        RsWithWhileExpSurrounder
    }
}

pub struct WhileNotExpressionPostfixTemplate {
    selector: RsExprParentsSelector,
}

surround_postfix_template!(
    WhileNotExpressionPostfixTemplate,
    "whilenot",
    "while !exp {}",
    bool_expr_selector()
);

impl SurroundPostfixTemplateBase for WhileNotExpressionPostfixTemplate {
    type Surrounder = RsWithWhileExpSurrounder;

    fn psi_info(&self) -> &dyn PostfixTemplatePsiInfo {
        &RsPostfixTemplatePsiInfo
    }

    fn get_surrounder(&self) -> RsWithWhileExpSurrounder {
        RsWithWhileExpSurrounder
    }

    fn get_wrapped_expression(&self, db: &RoverDb, expression: &PsiNode<RsNode>) -> RsExpr {
        expression.negate(db)
    }
}

pub struct ParenPostfixTemplate {
    selector: RsExprParentsSelector,
}

surround_postfix_template!(
    ParenPostfixTemplate,
    "par",
    "(expr)",
    RsExprParentsSelector::default()
);

impl SurroundPostfixTemplateBase for ParenPostfixTemplate {
    type Surrounder = RsWithParenthesesSurrounder;

    fn psi_info(&self) -> &dyn PostfixTemplatePsiInfo {
        &RsPostfixTemplatePsiInfo
    }

    fn get_surrounder(&self) -> RsWithParenthesesSurrounder {
        RsWithParenthesesSurrounder
    }
}
