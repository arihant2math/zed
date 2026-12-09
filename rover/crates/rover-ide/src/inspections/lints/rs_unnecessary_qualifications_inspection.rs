//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnnecessaryQualificationsInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    PathResolveStatus, RsPathExt as _, RsReferenceElement as _, RsReferenceElementBase as _,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::resolve::Namespaces;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsUseItem, RsVisRestriction};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::SyntaxElement;

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports paths with qualifiers that can be removed without changing the resolved item
/// (`unused_qualifications`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnnecessaryQualificationsInspection;

impl RsUnnecessaryQualificationsInspection {
    fn visit_path(&self, db: &RoverDb, path: &PsiNode<RsPath>, holder: &mut RsProblemsHolder<'_>) {
        let should_check_path = path.ancestor_strict::<PsiNode<RsUseItem>>(db).is_none()
            && path
                .ancestor_strict::<PsiNode<RsVisRestriction>>(db)
                .is_none()
            && path.root_path(db) == *path
            && can_be_shortened(db, path);
        if !should_check_path {
            return;
        }
        let Some(target) = self.get_unnecessarily_qualified_path(db, path) else {
            return;
        };
        let Some(path_rest_start) = target
            .reference_name_element(db)
            .map(|name| name.text_range().start())
        else {
            return;
        };
        let path_start = path.text_range().start();
        let range = TextRange::up_to(path_rest_start - path_start);

        let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
        if let Some(file) = path.containing_file(db) {
            let fix = SubstituteTextFix::delete(
                db,
                RsBundle::message("intention.name.remove.unnecessary.path.prefix", &[]),
                &file,
                TextRange::new(path_start, path_rest_start),
            );
            fixes.extend(fix.map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>));
        }
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            path,
            RsBundle::message("inspection.message.unnecessary.qualification", &[]),
            range,
            RsLintHighlightingType::UNUSED_SYMBOL,
            fixes,
        );
    }

    /// Consider a path like `a::b::c::d`. We try to walk it from the "root" (the rightmost
    /// sub-path): first `d`, then `c::d`, then `b::c::d`, etc. Once we find a path that resolves
    /// to the same item and is shorter than the original path, we return the sub-path of the
    /// original path it corresponds to.
    fn get_unnecessarily_qualified_path(
        &self,
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> Option<PsiNode<RsPath>> {
        if path.resolve_status(db) == PathResolveStatus::Unresolved {
            return None;
        }

        let target = path.reference(db)?.resolve(db)?;

        // From `a::b::c::d` generates paths `a::b::c::d`, `a::b::c`, `a::b` and `a`.
        let sub_paths: Vec<PsiNode<RsPath>> =
            std::iter::successors(Some(path.clone()), |sub_path| sub_path.qualifier(db)).collect();

        // If any part of the path has type qualifiers/arguments, we don't want to erase parts of that path to the
        // right of the type, because the qualifiers/arguments can be important for type inference.
        let last_sub_path_with_type = sub_paths
            .iter()
            .rposition(|sub_path| {
                sub_path.type_qual(db).is_some() || sub_path.type_argument_list(db).is_some()
            })
            .unwrap_or(0);

        let root_path_text = sub_paths.first()?.reference_name(db)?;

        //  From `a::b::c::d` generates strings `d`, `c::d`, `b::c::d`, `a::b::c::d`.
        let mut path_texts = vec![root_path_text.to_string()];
        for sub_path in &sub_paths[1..] {
            let name = sub_path
                .reference_name(db)
                .map_or_else(|| "null".to_owned(), |name| name.to_string());
            let accumulator = path_texts
                .last()
                .expect("invariant: `path_texts` is not empty");
            path_texts.push(format!("{name}::{accumulator}"));
        }

        let context = AnyRsElement::from_psi_node(path.upcast())?;
        let factory = RsCodeFragmentFactory::new(db);
        let base_path = path.base_path(db);
        for (sub_path, sub_path_text) in sub_paths
            .iter()
            .zip(&path_texts)
            .skip(last_sub_path_with_type)
        {
            let fragment_path = factory.create_path(
                sub_path_text,
                &context,
                PathParsingMode::Type,
                Namespaces::TYPES_N_VALUES_N_MACROS,
            );

            // If the subpath is resolvable, we want to ignore it if it is the last fragment ("base") of the original path.
            // However, leading `::` has to be handled in a special way.
            // If `a::b::c::d` resolves to the same item as `::a::b::c::d`, we don't want to ignore `a`.
            // To recognize this, we check if the current path corresponds to the base path, and if the base path
            // doesn't have a leading `::`. In that case, the paths are the same and there's nothing to shorten.
            // On the other hand, `subPathText` will never have a leading `::`, so if the base path has `::` and `a`
            // resolves to the same thing as `::a`, we can still shorten the path.
            let same_as_base = *sub_path == base_path && !base_path.has_colon_colon(db);
            let resolved =
                fragment_path.and_then(|fragment_path| fragment_path.reference(db)?.resolve(db));
            if resolved.as_ref() == Some(&target) && !same_as_base {
                return Some(sub_path.clone());
            }
        }
        None
    }
}

impl RsLocalInspectionTool for RsUnnecessaryQualificationsInspection {
    fn short_name(&self) -> &'static str {
        "RsUnnecessaryQualifications"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unnecessary.qualifications.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(path) = node_of::<RsPath>(element) {
            self.visit_path(db, &path, holder);
        }
    }
}

impl RsLintInspection for RsUnnecessaryQualificationsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedQualifications)
    }
}

fn can_be_shortened(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    path.path(db).is_some() || path.has_colon_colon(db)
}
