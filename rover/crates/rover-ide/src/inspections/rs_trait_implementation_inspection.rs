//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsTraitImplementationInspection.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::TraitImplementationInfo;
use rover_core::psi::ext::{
    AnyRsAbstractable, PsiElementExt, RsElementExt, RsFunctionExt, RsImplItemExt,
    RsNameIdentifierOwner, RsNamedElement, RsTraitRefExt,
};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsSelfParameter};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::fixes::add_definition_to_trait_fix::AddDefinitionToTraitFix;
use crate::fixes::add_self_fix::{AddSelfFix, SelfType};
use crate::fixes::remove_self_fix::RemoveSelfFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType, shift_into_element};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::refactoring::implement_members::implement_members_fix::ImplementMembersFix;

/// Checks trait impls: missing members (E0046), members not in the trait (E0407, E0437,
/// E0438), members of the wrong kind (E0323, E0324, E0325) and methods whose `self` parameter
/// (E0185, E0186) or number of parameters (E0050) differs from the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTraitImplementationInspection;

impl RsLocalInspectionTool for RsTraitImplementationInspection {
    fn short_name(&self) -> &'static str {
        "RsTraitImplementation"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.trait.implementation.display.name", &[])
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
        let Some(impl_) = element
            .as_node()
            .and_then(|node| RsImplItem::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        let Some(trait_) = trait_ref.resolve_to_trait(db) else {
            return;
        };
        let Some(trait_name) = trait_.name(db) else {
            return;
        };
        let Some(impl_info) = TraitImplementationInfo::create(db, &trait_, &impl_) else {
            return;
        };

        if !impl_.is_negative_impl(db) && !impl_info.missing_implementations.is_empty() {
            let missing = impl_info
                .missing_implementations
                .iter()
                .filter_map(|missing| missing.name(db).map(|name| format!("`{name}`")))
                .collect::<Vec<_>>()
                .join(", ");
            self.check_missing_implementations(db, &impl_, missing);
        }

        let trait_members_names: FxHashSet<SmolStr> = impl_info
            .declared
            .iter()
            .filter_map(|member| member.name(db))
            .collect();
        let impl_file = impl_.containing_file(db);
        let mut visited = FxHashSet::default();
        for impl_member in impl_info.implemented() {
            let Some(name) = impl_member.name(db) else {
                continue;
            };
            let key = (name, impl_member.element_type());
            if !visited.insert(key.clone()) {
                continue;
            }
            let Some(impl_member) = impl_info.implemented_by_name_and_type.get(&key) else {
                continue;
            };
            // ignore members expanded from macros
            if impl_member.containing_file(db) != impl_file {
                continue;
            }

            if trait_members_names.contains(&key.0) {
                let trait_member = impl_info.declared_by_name_and_type.get(&key);

                if let (
                    AnyRsAbstractable::Function(impl_fn),
                    Some(AnyRsAbstractable::Function(trait_fn)),
                ) = (impl_member, trait_member)
                {
                    check_trait_fn_impl_params(db, self.holder, impl_fn, trait_fn, &trait_name);
                }

                if trait_member.is_none() {
                    let Some(name_identifier) = impl_member.name_identifier(db) else {
                        continue;
                    };
                    let diagnostic = RsDiagnostic::new(
                        token_key(&name_identifier),
                        RsDiagnosticKind::MismatchMemberInTraitImplError {
                            member: impl_member.psi(),
                            trait_name: trait_name.clone(),
                        },
                    );
                    add_to_holder(db, self.holder, impl_member, diagnostic, Vec::new());
                }
            } else {
                let Some(name_identifier) = impl_member.name_identifier(db) else {
                    continue;
                };
                let diagnostic = RsDiagnostic::new(
                    token_key(&name_identifier),
                    RsDiagnosticKind::UnknownMemberInTraitError {
                        member: impl_member.psi(),
                        trait_name: trait_name.clone(),
                    },
                );
                let fixes = AddDefinitionToTraitFix::create_if_compatible(db, impl_member)
                    .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                    .into_iter()
                    .collect();
                add_to_holder(db, self.holder, impl_member, diagnostic, fixes);
            }
        }
    }
}

impl Visitor<'_, '_> {
    fn check_missing_implementations(
        &mut self,
        db: &RoverDb,
        impl_: &PsiNode<RsImplItem>,
        missing: String,
    ) {
        let node = impl_.syntax_node(db);
        let Some(impl_token) = node.impl_() else {
            return;
        };
        let end_element = match impl_.type_reference(db) {
            Some(type_reference) => type_reference.node_key(),
            None => token_key(&impl_token),
        };
        let diagnostic = RsDiagnostic::with_end_element(
            token_key(&impl_token),
            Some(end_element),
            RsDiagnosticKind::TraitItemsMissingImplError {
                missing,
                impl_: impl_.clone(),
            },
        );
        let fixes: Vec<Box<dyn LocalQuickFix>> =
            vec![Box::new(ImplementMembersFix::new(impl_.clone()))];
        add_to_holder(db, self.holder, impl_, diagnostic, fixes);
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

/// Reports `diagnostic` on a range inside `owner`, with `fixes` computed from the code.
fn add_to_holder(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    owner: &impl PsiElement,
    diagnostic: RsDiagnostic,
    fixes: Vec<Box<dyn LocalQuickFix>>,
) {
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    let Some(range) = shift_into_element(diagnostic.text_range(), owner) else {
        return;
    };
    holder.register_problem_with_highlight_type_and_range(
        db,
        owner,
        prepared.full_description(),
        highlight_type,
        range,
        fixes,
    );
}

/// Compares the `self` parameter and the number of parameters of the method `fn_` to those
/// of the trait method `super_fn` it implements.
fn check_trait_fn_impl_params(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    fn_: &PsiNode<RsFunction>,
    super_fn: &PsiNode<RsFunction>,
    trait_name: &str,
) {
    let Some(params) = fn_.value_parameter_list(db) else {
        return;
    };
    let self_arg = fn_.self_parameter(db);
    let super_self_parameter = super_fn.self_parameter(db);

    match (self_arg, super_self_parameter) {
        (Some(self_arg), None) => {
            let diagnostic = RsDiagnostic::new(
                self_arg.node_key(),
                RsDiagnosticKind::DeclMissingFromTraitError {
                    fn_: fn_.clone(),
                    super_fn: super_fn.clone(),
                    self_parameter: self_arg.clone(),
                },
            );
            let fixes = missing_self_fixes(db, fn_, super_fn, &self_arg);
            add_to_holder(db, holder, &self_arg, diagnostic, fixes);
        }
        (None, Some(super_self_parameter)) => {
            let diagnostic = RsDiagnostic::new(
                params.node_key(),
                RsDiagnosticKind::DeclMissingFromImplError {
                    fn_: fn_.clone(),
                    super_fn: super_fn.clone(),
                    self_parameter: super_self_parameter.clone(),
                },
            );
            let fixes = missing_self_fixes(db, super_fn, fn_, &super_self_parameter);
            add_to_holder(db, holder, &params, diagnostic, fixes);
        }
        _ => {}
    }

    let params_count = fn_.value_parameters(db).len();
    let super_params_count = super_fn.value_parameters(db).len();
    if params_count != super_params_count {
        let diagnostic = RsDiagnostic::new(
            params.node_key(),
            RsDiagnosticKind::TraitParamCountMismatchError {
                fn_: fn_.clone(),
                trait_name: SmolStr::new(trait_name),
                params_count,
                super_params_count,
            },
        );
        add_to_holder(db, holder, &params, diagnostic, Vec::new());
    }
}

/// The fixes removing `self` from `remove_element` and adding `self_parameter` to
/// `add_element`, offered for functions of workspace crates.
fn missing_self_fixes(
    db: &RoverDb,
    remove_element: &PsiNode<RsFunction>,
    add_element: &PsiNode<RsFunction>,
    self_parameter: &PsiNode<RsSelfParameter>,
) -> Vec<Box<dyn LocalQuickFix>> {
    let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
    if remove_element.containing_crate(db).origin() == PackageOrigin::Workspace {
        fixes.push(Box::new(RemoveSelfFix::new(db, remove_element.clone())));
    }
    if add_element.containing_crate(db).origin() == PackageOrigin::Workspace {
        fixes.push(Box::new(AddSelfFix::new(
            db,
            add_element.clone(),
            SelfType::from_self(db, self_parameter),
        )));
    }
    fixes
}
