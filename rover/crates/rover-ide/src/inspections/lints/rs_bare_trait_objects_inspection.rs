//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsBareTraitObjectsInspection.kt

use rover_base::bundle::RsBundle;
use std::sync::Arc;

use rover_core::psi::element::{PsiElement as _, PsiNode, RsNode};
use rover_core::psi::ext::{
    RsElementPsiElementExt as _, RsReferenceElement as _, RsTraitTypeExt as _,
    RsTypeReferenceExt as _,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsPathReferenceImplExt as _;
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, IdeFix, RsDiagnostic, RsDiagnosticKind, Severity,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode as _;
use rover_syntax::generated::nodes::{RsPathType, RsTraitItem, RsTraitType, RsTypeReference};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports trait objects without `dyn` (`bare_trait_objects`) in the 2018 edition and later.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsBareTraitObjectsInspection;

impl RsBareTraitObjectsInspection {
    fn visit_type_reference(
        &self,
        db: &RoverDb,
        type_reference: &PsiNode<RsTypeReference>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if !type_reference.is_at_least_edition_2018(db) {
            return;
        }
        if self.is_suppressed_for(db, &type_reference.psi()) {
            return;
        }

        let skipped = type_reference.skip_parens(db);
        let trait_type = skipped.cast::<RsTraitType>();
        let type_path = skipped
            .cast::<RsPathType>()
            .and_then(|path_type| path_type.path(db));
        let is_trait_type = trait_type.is_some()
            || type_path
                .as_ref()
                .and_then(|path| path.reference(db))
                .and_then(|reference| reference.deep_resolve(db))
                .is_some_and(|resolved| resolved.cast::<PsiNode<RsTraitItem>>().is_some());
        let is_self = type_path
            .as_ref()
            .is_some_and(|path| path.syntax_node(db).cself().is_some());
        let has_dyn = trait_type
            .as_ref()
            .is_some_and(|trait_type| trait_type.dyn_(db).is_some());
        let has_impl = trait_type
            .as_ref()
            .is_some_and(|trait_type| trait_type.is_impl(db));
        if !is_trait_type || is_self || has_dyn || has_impl {
            return;
        }

        let fix = || AddDynKeywordFix {
            element: type_reference.clone(),
        };
        let diagnostic = RsDiagnostic::new(
            type_reference.node_key(),
            RsDiagnosticKind::TraitObjectWithNoDyn {
                fix: FixDescriptor::Ide(IdeFix(Arc::new(fix()))),
            },
        );
        let prepared = diagnostic.prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };
        holder.register_problem_with_highlight_type(
            db,
            type_reference,
            prepared.full_description(),
            highlight_type,
            vec![Box::new(fix())],
        );
    }
}

impl RsLocalInspectionTool for RsBareTraitObjectsInspection {
    fn short_name(&self) -> &'static str {
        "RsBareTraitObjects"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.bare.trait.objects.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(type_reference) = node_of::<RsTypeReference>(element) {
            self.visit_type_reference(db, &type_reference, holder);
        }
    }
}

impl RsLintInspection for RsBareTraitObjectsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::BareTraitObjects)
    }
}

/// Replaces a bare trait object `Trait` with `dyn Trait`.
struct AddDynKeywordFix {
    element: PsiNode<RsTypeReference>,
}

impl LocalQuickFix for AddDynKeywordFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.add.dyn.keyword.to.trait.object", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(node) = self.element.try_syntax(db) else {
            return;
        };
        let type_element = self.element.skip_parens(db);
        let trait_text = match type_element.cast::<RsPathType>() {
            Some(path_type) => path_type.path(db).map(|path| path.text(db)),
            None => None,
        }
        .unwrap_or_else(|| type_element.text(db));
        let new = RsPsiFactory::new().create_dyn_trait_type(&trait_text);
        let mut editor = SyntaxEditor::new(node.clone());
        editor.replace(node, new.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add the `dyn` keyword: {error}");
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
