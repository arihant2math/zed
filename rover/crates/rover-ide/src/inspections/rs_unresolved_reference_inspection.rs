//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsUnresolvedReferenceInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::import::{ImportCandidate, Type as ImportContextType};
use rover_core::macros::proc::ProcMacroApplicationService;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsMod, CfgUtilsExt, PathResolveStatus, RsElementExt, RsPathExt, RsPossibleMacroCallExt,
    RsReferenceElement, RsReferenceElementBase,
};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsExternCrateItem, RsMetaItem, RsMethodCall, RsPath,
};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::fixes::qualify_path_fix::QualifyPathFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::import::auto_import_fix::{
    AutoImportFix, Context as AutoImportFixContext, Type as AutoImportFixType,
};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Reports unresolved paths, method calls and `extern crate` items, offering to import
/// the referenced items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsUnresolvedReferenceInspection {
    /// Whether unresolved references without import candidates whose resolution depends on
    /// types (and thus has a possibly high false positive rate) are not reported.
    pub ignore_without_quick_fix: bool,
}

/// The default of the `org.rust.insp.unresolved.reference.type.independent` registry key.
const REPORT_TYPE_INDEPENDENT_PATHS: bool = true;

impl Default for RsUnresolvedReferenceInspection {
    fn default() -> RsUnresolvedReferenceInspection {
        RsUnresolvedReferenceInspection {
            ignore_without_quick_fix: true,
        }
    }
}

/// Whether a path is unresolved and how to import the items it may refer to.
#[derive(Debug, Clone)]
pub struct PathInfo {
    pub is_path_unresolved: bool,
    pub context: Option<AutoImportFixContext>,
}

impl RsUnresolvedReferenceInspection {
    /// Whether `path` is unresolved and the import context for it; `None` if the path should
    /// not be reported at all.
    pub fn process_path(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<PathInfo> {
        path.reference(db)?;

        let root_path_parent = path.root_path(db).parent(db);
        if let Some(meta_item) = root_path_parent.and_then(|parent| parent.cast::<RsMetaItem>()) {
            if !meta_item.is_macro_call(db) || !ProcMacroApplicationService::is_fully_enabled() {
                return None;
            }
        }

        if path.is_inside_doc_link(db) {
            return None;
        }

        let is_path_unresolved = path.resolve_status(db) != PathResolveStatus::Resolved;
        let qualifier = path.qualifier(db);

        let context = match qualifier {
            None if is_path_unresolved => AutoImportFix::find_applicable_context_rs_path(
                db,
                path,
                ImportContextType::AutoImport,
            ),
            Some(qualifier) if is_path_unresolved => {
                // There is not sense to highlight path as unresolved
                // if qualifier cannot be resolved as well
                if qualifier.resolve_status(db) != PathResolveStatus::Resolved {
                    return None;
                }
                if qualifier
                    .reference(db)
                    .is_some_and(|reference| reference.multi_resolve(db).len() > 1)
                {
                    return None;
                }
                None
            }
            // Despite the fact that path is (multi)resolved by our resolve engine, it can be unresolved from
            // the view of the rust compiler. Specifically we resolve associated items even if corresponding
            // trait is not in the scope, so here we suggest importing such traits
            qualifier
                if (qualifier.is_some() || path.type_qual(db).is_some()) && !is_path_unresolved =>
            {
                AutoImportFix::find_applicable_context_for_assoc_item_path(db, path)
            }
            _ => None,
        };
        Some(PathInfo {
            is_path_unresolved,
            context,
        })
    }

    fn register_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &impl RsReferenceElement,
        context: Option<AutoImportFixContext>,
    ) {
        let candidates = context
            .as_ref()
            .map(|context| context.candidates.as_slice());
        let show_error = candidates.is_some_and(|candidates| !candidates.is_empty())
            || (!is_type_dependent_path(db, element) && REPORT_TYPE_INDEPENDENT_PATHS)
            || !self.ignore_without_quick_fix;
        if !show_error {
            return;
        }

        if element.should_ignore_unresolved_reference(db) {
            return;
        }

        let description = match element.reference_name(db) {
            None => RsBundle::message("inspection.message.unresolved.reference2", &[]),
            Some(name) => RsBundle::message("inspection.message.unresolved.reference", &[&name]),
        };
        let fixes = create_quick_fixes(db, candidates, element, context.as_ref());

        let range_in_element = match element.reference_name_element(db) {
            Some(name_element) => name_element
                .text_range()
                .relative_to(element.text_range())
                .unwrap_or_else(|| TextRange::up_to(element.text_range().len())),
            None => TextRange::up_to(element.text_range().len()),
        };
        holder.register_problem_with_highlight_type_and_range(
            db,
            element,
            description,
            ProblemHighlightType::LikeUnknownSymbol,
            range_in_element,
            fixes,
        );
    }
}

impl RsLocalInspectionTool for RsUnresolvedReferenceInspection {
    fn short_name(&self) -> &'static str {
        "RsUnresolvedReference"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.message.unresolved.reference2", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsUnresolvedReferenceInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        let psi = PsiNode::new(RsNode::from(node.clone()));
        if let Some(path) = PsiNode::<RsPath>::from_psi_node(psi.clone()) {
            self.visit_path(db, &path);
        } else if let Some(method_call) = PsiNode::<RsMethodCall>::from_psi_node(psi.clone()) {
            self.visit_method_call(db, &method_call);
        } else if let Some(extern_crate) = PsiNode::<RsExternCrateItem>::from_psi_node(psi) {
            self.visit_extern_crate_item(db, &extern_crate);
        }
    }
}

impl Visitor<'_, '_> {
    fn visit_path(&mut self, db: &RoverDb, path: &PsiNode<RsPath>) {
        let Some(info) = RsUnresolvedReferenceInspection::process_path(db, path) else {
            return;
        };
        if info.is_path_unresolved || info.context.is_some() {
            self.inspection
                .register_problem(db, self.holder, path, info.context);
        }
    }

    fn visit_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>) {
        let is_method_resolved = method_call
            .reference(db)
            .is_some_and(|reference| !reference.multi_resolve(db).is_empty());
        let context = AutoImportFix::find_applicable_context_rs_method_call(db, method_call);

        if !is_method_resolved || context.is_some() {
            self.inspection
                .register_problem(db, self.holder, method_call, context);
        }
    }

    fn visit_extern_crate_item(&mut self, db: &RoverDb, extern_crate: &PsiNode<RsExternCrateItem>) {
        let is_resolved = extern_crate
            .reference(db)
            .is_some_and(|reference| !reference.multi_resolve(db).is_empty());
        if is_resolved
            || RsElementExt::containing_crate(extern_crate, db).origin() != PackageOrigin::Workspace
        {
            return;
        }
        let (Some(name_element), Some(crate_name)) = (
            extern_crate.reference_name_element(db),
            extern_crate.reference_name(db),
        ) else {
            return;
        };
        let diagnostic = RsDiagnostic::new(
            token_key(&name_element),
            RsDiagnosticKind::CrateNotFoundError { crate_name },
        );
        let prepared = diagnostic.prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };
        let range_in_element = name_element
            .text_range()
            .relative_to(extern_crate.text_range())
            .unwrap_or_else(|| TextRange::up_to(extern_crate.text_range().len()));
        self.holder.register_problem_with_highlight_type_and_range(
            db,
            extern_crate,
            prepared.full_description(),
            highlight_type,
            range_in_element,
            Vec::new(),
        );
    }
}

fn token_key(token: &SyntaxToken) -> NodeKey {
    NodeKey::new(
        token.tree_id(),
        SyntaxNodePtr {
            raw_kind: token.kind(),
            range: token.text_range(),
        },
    )
}

/// Whether name resolution of `element` somehow depends on type information, e.g. on type
/// inference or the presence of impls.
fn is_type_dependent_path(db: &RoverDb, element: &impl RsReferenceElement) -> bool {
    // If `element` is not a path, then it is a method call, so it is type-dependent
    let Some(path) = element.psi().cast::<RsPath>() else {
        return true;
    };

    // Type-qualified path like `<Foo as Bar>::baz` is definitely type-dependent
    if path.type_qual(db).is_some() {
        return true;
    }

    // Now, the path without a qualifier (`foo` or `::foo`) is definitely NOT type-dependent
    let Some(qualifier) = path.path(db) else {
        return false;
    };

    // If the qualifier is unresolved, then the path *could* be type-dependent
    let Some(resolved_qualifier) = qualifier
        .reference(db)
        .and_then(|reference| reference.resolve(db))
    else {
        return true;
    };

    // The path is NOT type-dependent if its qualifier resolves to a module
    if resolved_qualifier.cast::<AnyRsMod>().is_some() {
        return false;
    }

    // A special heuristics for enums: a path like `Result::Ok` is considered NOT type-dependent despite
    // the fact that actually it can be type-dependent if `Ok` is an associated function name. We just
    // consider this as a very rare case due to Rust naming conventions
    if resolved_qualifier.cast::<PsiNode<RsEnumItem>>().is_some()
        && RsReferenceElementBase::reference_name(&path, db)
            .and_then(|name| name.chars().next())
            .is_some_and(char::is_uppercase)
    {
        return false;
    }

    // The path is considered type-dependent in other cases.
    // For instance, the path `Foo::bar` is type-dependent if `Foo` is a `struct`.
    true
}

/// The import fixes for `element`, and the fix qualifying the path if there is a single
/// candidate.
fn create_quick_fixes(
    _db: &RoverDb,
    candidates: Option<&[ImportCandidate]>,
    element: &impl RsReferenceElement,
    context: Option<&AutoImportFixContext>,
) -> Vec<Box<dyn LocalQuickFix>> {
    let Some(context) = context else {
        return Vec::new();
    };

    let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
    if let Some(candidates) = candidates.filter(|candidates| !candidates.is_empty()) {
        if let Some(any_element) = AnyRsElement::from_psi_node(element.psi()) {
            fixes.push(Box::new(AutoImportFix::new(any_element, context.clone())));
        }

        if context.type_ == AutoImportFixType::GeneralPath && candidates.len() == 1 {
            if let Some(path) = element.psi().cast::<RsPath>() {
                fixes.push(Box::new(QualifyPathFix::new(
                    path,
                    candidates[0].info.clone(),
                )));
            }
        }
    }
    fixes
}

pub trait RsUnresolvedReferenceInspectionExt {
    /// Whether unresolved references in the element are not reported: the element is under
    /// `#[cfg(test)]` of a crate with cyclic dev-dependencies.
    fn should_ignore_unresolved_reference(&self, db: &RoverDb) -> bool;
}

impl<T: RsElement + ?Sized> RsUnresolvedReferenceInspectionExt for T {
    fn should_ignore_unresolved_reference(&self, db: &RoverDb) -> bool {
        RsElementExt::containing_crate(self, db).has_cyclic_dev_dependencies()
            && self.is_under_cfg_test(db)
    }
}
