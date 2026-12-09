//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongAssocTypeArgumentsInspection.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    RsAbstractableExt, RsAbstractableOwner, RsNamedElement, RsPathExt, RsReferenceElement,
    RsReferenceElementBase, RsTraitOrImpl, RsTraitTypeExt,
};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsImplItem, RsPath, RsPathType, RsPolybound, RsTraitItem, RsTraitRef,
    RsTraitType, RsTypeAlias, RsTypeParamBounds, RsTypeQual,
};
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::completion::lookup_elements::LookupElementsRsElementExt;
use crate::fixes::add_assoc_type_bindings_fix::AddAssocTypeBindingsFix;
use crate::fixes::remove_assoc_type_binding_fix::RemoveAssocTypeBindingFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

pub use rover_core::utils::rs_diagnostic::MissingAssocTypeBinding;

/// Inspection that detects the E0191 and E0220 errors: missing and unknown associated type
/// bindings of trait references.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongAssocTypeArgumentsInspection;

impl RsLocalInspectionTool for RsWrongAssocTypeArgumentsInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongAssocTypeArguments"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.wrong.assoc.type.arguments.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        if let Some(trait_ref) = RsTraitRef::cast(node.clone()).map(PsiNode::new) {
            let Some(path) = trait_ref.path(db) else {
                return;
            };
            let element = AnyRsElement::from(trait_ref);
            check_assoc_types(db, self.holder, &element, &path);
        } else if let Some(path_type) = RsPathType::cast(node.clone()).map(PsiNode::new) {
            let Some(path) = path_type.path(db) else {
                return;
            };
            if path.reference_name(db).as_deref() == Some("Self") {
                return;
            }
            let element = AnyRsElement::from(path_type);
            check_assoc_types(db, self.holder, &element, &path);
        }
    }
}

/// Checks the associated type bindings of `path`, the path of the trait reference or the
/// path type `element`.
fn check_assoc_types(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsElement,
    path: &PsiNode<RsPath>,
) {
    let Some(trait_) = path
        .reference(db)
        .and_then(|reference| reference.resolve(db))
        .and_then(|resolved| resolved.cast::<PsiNode<RsTraitItem>>())
    else {
        return;
    };
    let arguments = path.type_argument_list(db);
    let assoc_arguments = arguments
        .as_ref()
        .map(|arguments| arguments.assoc_type_binding_list(db));
    let mut assoc_argument_map = IndexMap::new();
    for binding in assoc_arguments.iter().flatten() {
        let Some(binding_path) = binding.path(db).filter(|path| !path.has_colon_colon(db)) else {
            continue;
        };
        if let Some(name) = RsReferenceElementBase::reference_name(&binding_path, db) {
            assoc_argument_map.insert(name, binding.clone());
        }
    }

    let mut assoc_types = IndexMap::new();
    for assoc_type in trait_.associated_types_transitively(db) {
        if let Some(identifier) = assoc_type.syntax_node(db).identifier() {
            assoc_types.insert(SmolStr::new(identifier.text()), assoc_type);
        }
    }

    if assoc_arguments.is_some() {
        check_unknown_assoc_types(db, holder, &assoc_argument_map, &assoc_types, &trait_);
    }

    let parent = element.parent(db);
    // Do not check missing associated types in:
    // super trait and generic bounds
    // impl Trait for ...
    // Fn traits
    // impl Trait
    // type qual
    let is_impl_trait_ref = parent
        .as_ref()
        .and_then(|parent| parent.cast::<RsImplItem>())
        .and_then(|impl_| impl_.trait_ref(db))
        .is_some_and(|trait_ref| trait_ref.node_key() == element.node_key());
    if element
        .ancestor_strict::<PsiNode<RsTypeParamBounds>>(db)
        .is_some()
        || is_impl_trait_ref
        || trait_.is_fn_like_trait(db)
        || is_impl_trait(db, element)
        || parent.is_some_and(|parent| parent.cast::<RsTypeQual>().is_some())
    {
        return;
    }

    check_missing_assoc_types(db, holder, element, &assoc_argument_map, &assoc_types);
}

/// Reports the bindings of associated types that `trait_` doesn't have.
fn check_unknown_assoc_types(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    assoc_arguments: &IndexMap<SmolStr, PsiNode<RsAssocTypeBinding>>,
    assoc_types: &IndexMap<SmolStr, PsiNode<RsTypeAlias>>,
    trait_: &PsiNode<RsTraitItem>,
) {
    for (name, argument) in assoc_arguments {
        if assoc_types.contains_key(name) {
            continue;
        }
        let Some(trait_name) = trait_.name(db) else {
            continue;
        };
        let diagnostic = RsDiagnostic::new(
            argument.node_key(),
            RsDiagnosticKind::UnknownAssocTypeBinding {
                element: argument.clone(),
                name: name.clone(),
                trait_: trait_name,
            },
        );
        let fixes: Vec<Box<dyn LocalQuickFix>> =
            vec![Box::new(RemoveAssocTypeBindingFix::new(argument.upcast()))];
        add_to_holder(db, holder, argument, &diagnostic, fixes);
    }
}

/// Reports the associated types of `required_assoc_types` that are not bound.
fn check_missing_assoc_types(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsElement,
    assoc_argument_map: &IndexMap<SmolStr, PsiNode<RsAssocTypeBinding>>,
    required_assoc_types: &IndexMap<SmolStr, PsiNode<RsTypeAlias>>,
) {
    let mut missing_types = Vec::new();
    for (name, assoc_type) in required_assoc_types {
        if assoc_argument_map.contains_key(name) {
            continue;
        }
        let RsAbstractableOwner::Trait(trait_) = assoc_type.owner(db) else {
            continue;
        };
        let Some(trait_name) = trait_.name(db) else {
            continue;
        };
        missing_types.push(MissingAssocTypeBinding {
            name: name.clone(),
            trait_: trait_name,
        });
    }
    if missing_types.is_empty() {
        return;
    }
    missing_types.sort_by(|a, b| a.name.cmp(&b.name));
    let fixes: Vec<Box<dyn LocalQuickFix>> = vec![Box::new(AddAssocTypeBindingsFix::new(
        element.clone(),
        missing_types.iter().map(|it| it.name.to_string()).collect(),
    ))];
    let diagnostic = RsDiagnostic::new(
        element.node_key(),
        RsDiagnosticKind::MissingAssocTypeBindings {
            element: element.clone(),
            missing_types,
        },
    );
    add_to_holder(db, holder, element, &diagnostic, fixes);
}

/// Whether `element` is the trait reference of an `impl Trait` type, as in
/// `fn foo(_: impl Trait)`.
fn is_impl_trait(db: &RoverDb, element: &AnyRsElement) -> bool {
    if !matches!(element, AnyRsElement::TraitRef(_)) {
        return false;
    }
    let Some(grandparent) = element
        .parent(db)
        .and_then(|parent| parent.parent(db))
        .and_then(|grandparent| grandparent.cast::<RsPolybound>())
    else {
        return false;
    };
    grandparent
        .parent(db)
        .and_then(|parent| parent.cast::<RsTraitType>())
        .is_some_and(|trait_type| trait_type.is_impl(db))
}

fn add_to_holder(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &impl PsiElement,
    diagnostic: &RsDiagnostic,
    fixes: Vec<Box<dyn LocalQuickFix>>,
) {
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    holder.register_problem_with_highlight_type(
        db,
        element,
        prepared.full_description(),
        highlight_type,
        fixes,
    );
}
