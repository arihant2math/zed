//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDuplicatedTraitMethodBindingInspection.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    RsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsNamedElement,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsPatBinding};
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::refactoring::extraxt_expression_utils::ExtraxtExpressionUtilsExt;

/// Detects parameters of abstract trait methods that bind the same name.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDuplicatedTraitMethodBindingInspection;

impl RsLocalInspectionTool for RsDuplicatedTraitMethodBindingInspection {
    fn short_name(&self) -> &'static str {
        "RsDuplicatedTraitMethodBinding"
    }

    fn display_name(&self) -> String {
        RsBundle::message("duplicated.trait.method.parameter.binding", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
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
        let Some(function) = element
            .as_node()
            .and_then(|node| RsFunction::cast(node.clone()))
        else {
            return;
        };
        let function = PsiNode::new(function);
        if !matches!(function.owner(db), RsAbstractableOwner::Trait(_)) {
            return;
        }
        if !function.is_abstract(db) {
            return;
        }

        let Some(parameters) = function.value_parameter_list(db) else {
            return;
        };
        let mut bindings: IndexMap<SmolStr, Vec<PsiNode<RsPatBinding>>> = IndexMap::new();
        for parameter in parameters.value_parameter_list(db) {
            let Some(binding) = parameter
                .try_syntax_node(db)
                .and_then(|parameter| parameter.pat())
                .and_then(|pat| PsiNode::new(pat).find_binding(db))
            else {
                continue;
            };
            let Some(name) = binding.name(db) else {
                continue;
            };
            let set = bindings.entry(name).or_default();
            if !set.contains(&binding) {
                set.push(binding);
            }
        }

        for (name, bindings) in bindings {
            if bindings.len() <= 1 {
                continue;
            }
            for binding in bindings {
                self.holder.register_problem(
                    db,
                    &binding,
                    RsBundle::message(
                        "inspection.message.duplicated.parameter.name.consider.renaming.it",
                        &[&name],
                    ),
                    Vec::new(),
                );
            }
        }
    }
}
