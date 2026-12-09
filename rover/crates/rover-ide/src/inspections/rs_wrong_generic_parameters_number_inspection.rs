//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongGenericParametersNumberInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsGenericParameter, RsAbstractable, RsAbstractableExt,
    RsGenericDeclaration, RsGenericDeclarationExt,
};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsTypeAlias};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0049 error: trait members implemented with a different number
/// of type or const parameters than declared in the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongGenericParametersNumberInspection;

impl RsWrongGenericParametersNumberInspection {
    /// Compares the number of parameters of `item` (a method or an associated type) selected
    /// by `get_parameters` with that of the trait member it implements. `param_type` is `type`
    /// or `const`.
    fn check_parameters<T: RsAbstractable + RsGenericDeclaration>(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        item: &T,
        param_type: &str,
        get_parameters: fn(&RoverDb, &AnyRsGenericDeclaration) -> Vec<AnyRsGenericParameter>,
    ) {
        let Some(item_name) = item.name(db) else {
            return;
        };
        let item_type = match item.psi().kind() {
            SyntaxKind::FUNCTION => "Method",
            SyntaxKind::TYPE_ALIAS => "Type",
            _ => return,
        };
        let Some(super_item) = item
            .super_item(db)
            .and_then(|super_item| AnyRsGenericDeclaration::from_psi_node(super_item.psi()))
        else {
            return;
        };
        let Some(declaration) = AnyRsGenericDeclaration::from_psi_node(item.psi()) else {
            return;
        };
        let (to_highlight, key, range_in_element) = match item.type_parameter_list(db) {
            Some(list) => (
                list.psi(),
                list.node_key(),
                TextRange::up_to(list.text_range().len()),
            ),
            None => {
                let Some(name_identifier) = item.name_identifier(db) else {
                    return;
                };
                let range = name_identifier
                    .text_range()
                    .relative_to(item.text_range())
                    .unwrap_or_else(|| TextRange::up_to(item.text_range().len()));
                (item.psi(), token_key(&name_identifier), range)
            }
        };

        let type_parameters = get_parameters(db, &declaration).len();
        let super_type_parameters = get_parameters(db, &super_item).len();
        if type_parameters == super_type_parameters {
            return;
        }

        let param_name = format!("{param_type} {}", pluralize("parameter", type_parameters));
        let super_param_name = format!(
            "{param_type} {}",
            pluralize("parameter", super_type_parameters)
        );
        let problem_text = RsBundle::message(
            "inspection.message.has.but.its.trait.declaration.has",
            &[
                &item_type,
                &item_name,
                &type_parameters,
                &param_name,
                &super_type_parameters,
                &super_param_name,
            ],
        );
        let diagnostic = RsDiagnostic::new(
            key,
            RsDiagnosticKind::WrongNumberOfGenericParameters {
                error_text: problem_text,
            },
        );
        let prepared = diagnostic.prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };
        holder.register_problem_with_highlight_type_and_range(
            db,
            &to_highlight,
            prepared.full_description(),
            highlight_type,
            range_in_element,
            Vec::new(),
        );
    }
}

impl RsLocalInspectionTool for RsWrongGenericParametersNumberInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongGenericParametersNumber"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.generic.parameters.number.display.name",
            &[],
        )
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
    inspection: &'a RsWrongGenericParametersNumberInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        if let Some(function) = RsFunction::cast(node.clone()).map(PsiNode::new) {
            self.check_parameters(db, &function);
        } else if let Some(alias) = RsTypeAlias::cast(node.clone()).map(PsiNode::new) {
            self.check_parameters(db, &alias);
        }
    }
}

impl Visitor<'_, '_> {
    fn check_parameters<T: RsAbstractable + RsGenericDeclaration>(
        &mut self,
        db: &RoverDb,
        item: &T,
    ) {
        self.inspection
            .check_parameters(db, self.holder, item, "type", |db, declaration| {
                declaration.get_generic_parameters(db, false, true, false)
            });
        self.inspection
            .check_parameters(db, self.holder, item, "const", |db, declaration| {
                declaration.get_generic_parameters(db, false, false, true)
            });
    }
}

fn pluralize(word: &str, count: usize) -> String {
    if count == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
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
