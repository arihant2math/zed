//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImportForPatternIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMatchArm, RsPatBinding, RsPatIdent};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::inspections::import::auto_import_fix::{self, AutoImportFix};
use crate::intentions::RsElementBaseIntentionAction;

/// Imports an unresolved binding of a match arm pattern that is meant to be a path, e.g. an
/// enum variant.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddImportForPatternIntention;

pub struct AddImportForPatternIntentionContext {
    pub pat: PsiNode<RsPatIdent>,
    pub context: auto_import_fix::Context,
}

impl RsElementBaseIntentionAction for AddImportForPatternIntention {
    type Ctx = AddImportForPatternIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.import", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.import.for.path.in.pattern", &[])
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImportForPatternIntentionContext> {
        let pat = PsiNode::new(element.parent_ancestors().find_map(RsPatBinding::cast)?);
        let pat_syntax = pat.syntax_node(db);
        if pat_syntax.binding_mode().is_some() {
            return None;
        }
        let pat_ident = pat_syntax.syntax().parent().and_then(RsPatIdent::cast)?;
        let match_arm = pat_ident
            .syntax()
            .ancestors()
            .skip(1)
            .find_map(RsMatchArm::cast)?;
        let arm_pat = match_arm.pat()?;
        if !pat_ident
            .syntax()
            .ancestors()
            .any(|ancestor| ancestor == *arm_pat.syntax())
        {
            return None;
        }
        if !pat.reference(db)?.multi_resolve(db).is_empty() {
            return None;
        }

        let context = AutoImportFix::find_applicable_context_rs_pat_binding(db, &pat)?;
        Some(AddImportForPatternIntentionContext {
            pat: PsiNode::new(pat_ident),
            context,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImportForPatternIntentionContext) {
        let element = AnyRsElement::from(applicable.pat);
        AutoImportFix::new(element.clone(), applicable.context).invoke(ctx, &element);
    }
}
