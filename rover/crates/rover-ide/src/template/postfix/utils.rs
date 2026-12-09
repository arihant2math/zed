//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/utils.kt

use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_core::utils::RsBooleanExpUtilsPsiElementExt;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsTypeReference};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::ActionContext;

/// Creates the expressions a postfix template is applied to, IntelliJ's `PostfixTemplatePsiInfo`.
pub trait PostfixTemplatePsiInfo: Send + Sync {
    fn get_negated_expression(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> RsExpr;

    fn create_expression(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        prefix: &str,
        suffix: &str,
    ) -> RsExpr;
}

pub(crate) struct RsPostfixTemplatePsiInfo;

impl PostfixTemplatePsiInfo for RsPostfixTemplatePsiInfo {
    fn get_negated_expression(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> RsExpr {
        element.negate(db)
    }

    fn create_expression(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        prefix: &str,
        suffix: &str,
    ) -> RsExpr {
        RsPsiFactory::new().create_expression(&format!("{prefix}{}{suffix}", context.text(db)))
    }
}

/// Finds the elements a postfix template can be applied to at the caret, IntelliJ's
/// `PostfixTemplateExpressionSelector`.
pub trait PostfixTemplateExpressionSelector: Send + Sync {
    fn has_expression(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool;

    fn get_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>>;

    /// The text an expression is shown with when the user chooses between several of them.
    fn render(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String;
}

/// A selector that keeps the candidate elements ending at the caret and satisfying an additional
/// condition, IntelliJ's `PostfixTemplateExpressionSelectorBase`.
pub trait PostfixTemplateExpressionSelectorBase: Send + Sync {
    fn additional_condition(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool;

    fn get_non_filtered_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>>;

    fn get_border_offset_filter(&self, element: &PsiNode<RsNode>, offset: TextSize) -> bool {
        element.text_range().end() == offset
    }

    fn get_filters(&self, db: &RoverDb, element: &PsiNode<RsNode>, offset: TextSize) -> bool {
        self.get_border_offset_filter(element, offset) && self.additional_condition(db, element)
    }

    /// Whether `element` contains no syntax errors.
    fn get_psi_error_filter(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        !element
            .syntax(db)
            .descendants_with_tokens()
            .any(|it| it.kind() == SyntaxKind::ERROR.raw())
    }

    fn filtered_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        self.get_non_filtered_expressions(db, context, document, offset)
            .into_iter()
            .filter(|element| self.get_filters(db, element, offset))
            .collect()
    }

    fn get_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        self.filtered_expressions(db, context, document, offset)
    }
}

impl<T: PostfixTemplateExpressionSelectorBase> PostfixTemplateExpressionSelector for T {
    fn has_expression(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool {
        !PostfixTemplateExpressionSelectorBase::get_expressions(
            self,
            db,
            context,
            copy_document,
            new_offset,
        )
        .is_empty()
    }

    fn get_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        PostfixTemplateExpressionSelectorBase::get_expressions(self, db, context, document, offset)
    }

    fn render(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
        element.text(db)
    }
}

pub type RsExprPredicate = Box<dyn Fn(&RoverDb, &PsiNode<RsExpr>) -> bool + Send + Sync>;

/// Selects the expressions enclosing the caret up to the nearest block.
pub struct RsExprParentsSelector {
    pred: RsExprPredicate,
}

impl RsExprParentsSelector {
    pub fn new(
        pred: impl Fn(&RoverDb, &PsiNode<RsExpr>) -> bool + Send + Sync + 'static,
    ) -> RsExprParentsSelector {
        RsExprParentsSelector {
            pred: Box::new(pred),
        }
    }
}

impl Default for RsExprParentsSelector {
    fn default() -> RsExprParentsSelector {
        RsExprParentsSelector::new(|_, _| true)
    }
}

impl PostfixTemplateExpressionSelectorBase for RsExprParentsSelector {
    fn additional_condition(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        element
            .cast::<RsExpr>()
            .is_some_and(|expr| (self.pred)(db, &expr))
    }

    fn get_non_filtered_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        _document: &Document,
        _offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        context
            .ancestors(db)
            .take_while(|it| it.cast::<RsBlock>().is_none())
            .filter(|it| it.cast::<RsExpr>().is_some())
            .collect()
    }

    /// `PostfixTemplateWithExpressionSelector` picks only one of the expressions in unit tests,
    /// so they get the outermost one.
    fn get_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        let expressions = self.filtered_expressions(db, context, document, offset);
        if is_unit_test_mode() {
            expressions.into_iter().last().into_iter().collect()
        } else {
            expressions
        }
    }
}

/// Selects the type references enclosing the caret.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTypeParentsSelector;

impl RsTypeParentsSelector {
    pub fn new() -> RsTypeParentsSelector {
        RsTypeParentsSelector
    }
}

impl PostfixTemplateExpressionSelectorBase for RsTypeParentsSelector {
    fn additional_condition(&self, _db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        element.cast::<RsTypeReference>().is_some()
    }

    fn get_non_filtered_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        _document: &Document,
        _offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        context
            .ancestors(db)
            .filter(|it| it.cast::<RsTypeReference>().is_some())
            .collect()
    }
}

pub trait UtilsExt {
    fn is_bool(&self, db: &RoverDb) -> bool;
}

impl UtilsExt for PsiNode<RsExpr> {
    fn is_bool(&self, db: &RoverDb) -> bool {
        matches!(self.type_(db).kind(), TyKind::Bool(_))
    }
}

/// Replaces `old` with `new` in the file of the editor, commits the change and returns the
/// inserted node.
pub(crate) fn replace_and_find_inserted(
    ctx: &mut ActionContext<'_>,
    old: SyntaxNode,
    new: SyntaxNode,
) -> Option<SyntaxNode> {
    let db = ctx.db;
    let file_id = ctx.editor()?.file_id();
    let inserted_range = TextRange::at(old.text_range().start(), new.text_range().len());
    let inserted_kind = new.kind();
    let mut editor = SyntaxEditor::new(old.clone());
    editor.replace(old, new);
    if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
        tracing::error!("cannot replace the postfix template expression: {error}");
        return None;
    }
    let root = db.rust_syntax(file_id)?;
    let covering = root.covering_element(inserted_range);
    let start = covering.as_node().cloned().or_else(|| covering.parent())?;
    start
        .ancestors()
        .find(|node| node.text_range() == inserted_range && node.kind() == inserted_kind)
}
