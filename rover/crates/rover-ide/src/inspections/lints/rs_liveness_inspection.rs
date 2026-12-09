//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLivenessInspection.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::dfa::liveness::DeclarationKind;
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsElementExt as _;
use rover_core::psi::element::{
    AnyRsInferenceContextOwner, AnyRsNamedElement, FromPsiNode as _, PsiElement as _, PsiNode,
    RsNode,
};
use rover_core::psi::ext::{
    CfgUtilsExt as _, PsiElementExt as _, RsAbstractableExt as _, RsAbstractableOwner,
    RsElementExt as _, RsFunctionExt as _, RsMacroCallExt as _, RsMacroDefinitionBase as _,
    RsNamedElement as _, RsPatBindingExt as _, RsPossibleMacroCallExt as _,
    RsReferenceElement as _,
};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::types::extensions::ExtensionsRsInferenceContextOwnerExt as _;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAsmMacroArgument, RsFunction, RsMacroCall, RsOrPat, RsPatBinding, RsStructLiteral,
};
use rover_syntax::red::{SyntaxElement, TreeOrigin};

use crate::fixes::remove_parameter_fix::RemoveParameterFix;
use crate::fixes::remove_variable_fix::RemoveVariableFix;
use crate::fixes::rename_fix::RenameFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports parameters, variables and bindings that are never used (`unused_variables`), based on
/// the liveness analysis of function bodies.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsLivenessInspection;

impl RsLivenessInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        func: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        // Disable inside doc tests
        if func.is_doctest_injection(db) {
            return;
        }

        // Don't analyze functions with unresolved macro calls
        let has_unresolved_macro_call = func
            .descendants_with_macros_of_type::<PsiNode<RsMacroCall>>(db)
            .iter()
            .any(|macro_call| {
                let Some(macro_def) = macro_call.resolve_to_macro(db) else {
                    return true;
                };
                if macro_def.has_rustc_builtin_macro(db) {
                    return false;
                }
                if macro_call.syntax_node(db).macro_argument().is_none()
                    && macro_def.containing_crate(db).origin() == PackageOrigin::Stdlib
                {
                    return false;
                }
                macro_call.expansion(db).is_none()
            });
        if has_unresolved_macro_call {
            return;
        }

        // Don't analyze functions with unresolved struct literals, e.g.:
        // let x = 1;
        // S { x }
        if func
            .descendants_with_macros_of_type::<PsiNode<RsStructLiteral>>(db)
            .iter()
            .any(|struct_literal| {
                struct_literal
                    .syntax_node(db)
                    .path()
                    .map(PsiNode::new)
                    .and_then(|path| path.reference(db))
                    .and_then(|reference| reference.resolve(db))
                    .is_none()
            })
        {
            return;
        }

        // TODO: Remove this check when type inference is implemented for `asm!` macro calls
        if !func
            .descendants_with_macros_of_type::<PsiNode<RsAsmMacroArgument>>(db)
            .is_empty()
        {
            return;
        }

        let Some(liveness) = AnyRsInferenceContextOwner::from_psi_node(func.psi())
            .and_then(|owner| owner.liveness(db))
        else {
            return;
        };

        for dead_declaration in &liveness.dead_declarations {
            let Some(name) = dead_declaration.binding.name(db) else {
                continue;
            };
            if name.starts_with('_') {
                continue;
            }
            self.register_unused_problem(
                db,
                holder,
                &dead_declaration.binding,
                &name,
                dead_declaration.kind,
                func,
            );
        }
    }

    fn register_unused_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        binding: &PsiNode<RsPatBinding>,
        name: &str,
        kind: DeclarationKind,
        function: &PsiNode<RsFunction>,
    ) {
        if !is_physical(db, &binding.psi()) {
            return;
        }

        if binding.is_cfg_unknown(db) {
            return;
        }

        // TODO: remove this check when multi-resolve for `RsOrPat` is implemented
        if binding.ancestor_strict::<PsiNode<RsOrPat>>(db).is_some() {
            return;
        }

        let top_level_pattern = binding.top_level_pattern(db);
        let is_simple_pat = top_level_pattern.kind() == SyntaxKind::PAT_IDENT;
        let message = if is_simple_pat {
            match kind {
                DeclarationKind::Parameter => {
                    RsBundle::message("inspection.message.parameter.never.used", &[&name])
                }
                DeclarationKind::Variable => {
                    RsBundle::message("inspection.message.variable.never.used", &[&name])
                }
            }
        } else {
            RsBundle::message("inspection.message.binding.never.used", &[&name])
        };

        let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
        if let Some(named) = AnyRsNamedElement::from_psi_node(binding.psi()) {
            let new_name = format!("_{name}");
            let fix_name = RenameFix::default_fix_name(&new_name);
            fixes.push(Box::new(RenameFix::new(named, new_name, fix_name)));
        }
        if is_simple_pat {
            match kind {
                DeclarationKind::Parameter => {
                    let owner = function.owner(db);
                    let is_trait_or_trait_impl =
                        owner.is_trait_impl() || matches!(owner, RsAbstractableOwner::Trait(_));
                    if !is_trait_or_trait_impl && !function.is_proc_macro_def(db) {
                        fixes.push(Box::new(RemoveParameterFix::new(
                            binding.clone(),
                            name.to_owned(),
                        )));
                    }
                }
                DeclarationKind::Variable => {
                    let is_let_decl = top_level_pattern
                        .parent(db)
                        .is_some_and(|parent| parent.kind() == SyntaxKind::LET_DECL);
                    if is_let_decl {
                        fixes.push(Box::new(RemoveVariableFix::new(
                            binding.clone(),
                            name.to_owned(),
                        )));
                    }
                }
            }
        }

        self.register_lint_problem(
            db,
            holder,
            binding,
            message,
            RsLintHighlightingType::UNUSED_SYMBOL,
            fixes,
        );
    }
}

impl RsLocalInspectionTool for RsLivenessInspection {
    fn short_name(&self) -> &'static str {
        "RsLiveness"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.liveness.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(func) = node_of::<RsFunction>(element) {
            self.visit_function(db, &func, holder);
        }
    }
}

impl RsLintInspection for RsLivenessInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedVariables)
    }
}

/// Whether `element` belongs to a real tree rather than to an in-memory copy, such as a
/// completion copy of a file or a synthetic tree.
fn is_physical(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    if element.tree_id().is_physical() {
        return true;
    }
    let Some(root) = element.try_syntax(db).map(|it| it.root()) else {
        return true;
    };
    match root.origin() {
        TreeOrigin::Physical(_)
        | TreeOrigin::MacroExpansion { .. }
        | TreeOrigin::Doctest { .. } => true,
        TreeOrigin::CodeFragment { .. } => {
            RsCodeFragment::from_root(&root).is_none_or(|fragment| fragment.is_physical())
        }
        TreeOrigin::Synthetic { .. } => false,
    }
}
