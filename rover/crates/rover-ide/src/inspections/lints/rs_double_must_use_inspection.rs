//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsDoubleMustUseInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{
    AnyRsItemElement, FromPsiNode as _, PsiElement as _, PsiNode, RsNode,
};
use rover_core::psi::ext::{AnyRsAttr, RsDocAndAttributeOwnerExt as _, RsFunctionExt as _};
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Removes a `#[must_use]` attribute.
struct FixRemoveMustUseAttr {
    element: PsiNode<RsNode>,
}

impl LocalQuickFix for FixRemoveMustUseAttr {
    fn name(&self) -> String {
        RsBundle::message("inspection.DoubleMustUse.FixRemoveMustUseAttr.name", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let Some(node) = self.element.try_syntax(ctx.db) else {
            return;
        };
        let mut editor = SyntaxEditor::new(node.clone());
        let is_whitespace = |token: &SyntaxToken| token.kind() == SyntaxKind::WHITE_SPACE.raw();
        let element = SyntaxElement::from(node.clone());
        if element.prev_token().is_none_or(|prev| is_whitespace(&prev))
            && let Some(next) = element.next_token().filter(is_whitespace)
        {
            editor.delete(next);
        }
        editor.delete(node);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove the `#[must_use]` attribute: {error}");
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Analogue of Clippy's `double_must_use`: reports `#[must_use]` on functions returning a
/// `#[must_use]` type.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsDoubleMustUseInspection;

impl RsDoubleMustUseInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        const MUST_USE_ATTR_NAME: &str = "must_use";
        let Some(meta_item_on_func) = o.find_first_meta_item(db, MUST_USE_ATTR_NAME) else {
            return;
        };
        let attr_type_item = match o.norm_return_type(db).kind() {
            TyKind::Adt(adt) => AnyRsItemElement::from_psi_node(adt.item.psi()),
            _ => None,
        };
        let Some(attr_type_item) = attr_type_item else {
            return;
        };
        if attr_type_item
            .find_first_meta_item(db, MUST_USE_ATTR_NAME)
            .is_none()
        {
            return;
        }

        let description = RsBundle::message("inspection.DoubleMustUse.description", &[]);
        let highlighting = RsLintHighlightingType::WEAK_WARNING;
        let attr = meta_item_on_func
            .parent(db)
            .and_then(AnyRsAttr::from_psi_node);
        match attr {
            Some(attr) => {
                let fixes: Vec<Box<dyn LocalQuickFix>> = vec![Box::new(FixRemoveMustUseAttr {
                    element: attr.psi(),
                })];
                self.register_lint_problem(db, holder, &attr, description, highlighting, fixes);
            }
            None => self.register_lint_problem(
                db,
                holder,
                &meta_item_on_func,
                description,
                highlighting,
                Vec::new(),
            ),
        }
    }
}

impl RsLocalInspectionTool for RsDoubleMustUseInspection {
    fn short_name(&self) -> &'static str {
        "RsDoubleMustUse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.double.must.use.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(function) = node_of::<RsFunction>(element) {
            self.visit_function(db, &function, holder);
        }
    }
}

impl RsLintInspection for RsDoubleMustUseInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::DoubleMustUse)
    }
}
