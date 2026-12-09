//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongLifetimeParametersNumberInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, RsGenericDeclarationExt, RsMethodOrPathExt, RsPathExt,
    RsReferenceElement,
};
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsFnPointerType, RsFunction, RsPath, RsPathType, RsRefLikeType, RsTypeReference,
};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::lints::rs_needless_lifetimes_inspection::RsNeedlessLifetimesInspectionRsFunctionExt;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects a wrong number of lifetime arguments (E0107) and missing lifetime specifiers
/// (E0106).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongLifetimeParametersNumberInspection;

impl RsLocalInspectionTool for RsWrongLifetimeParametersNumberInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongLifetimeParametersNumber"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.lifetime.parameters.number.display.name",
            &[],
        )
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
        if let Some(type_) = RsPathType::cast(node.clone()).map(PsiNode::new) {
            self.visit_path_type(db, &type_);
        } else if let Some(type_) = RsRefLikeType::cast(node.clone()).map(PsiNode::new) {
            self.visit_ref_like_type(db, &type_);
        } else if let Some(function) = RsFunction::cast(node.clone()).map(PsiNode::new) {
            self.visit_function(db, &function);
        }
    }
}

impl Visitor<'_, '_> {
    fn visit_path_type(&mut self, db: &RoverDb, type_: &PsiNode<RsPathType>) {
        let Some(path) = type_.path(db) else {
            return;
        };

        // Don't apply generic declaration checks to Fn-traits and `Self`
        if path.value_parameter_list(db).is_some() || path.has_cself(db) {
            return;
        }

        let Some(params_decl) = path
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|resolved| resolved.cast::<AnyRsGenericDeclaration>())
        else {
            return;
        };
        let expected_lifetimes = params_decl.lifetime_parameters(db).len();
        let actual_lifetimes = path.lifetime_arguments(db).len();
        if expected_lifetimes == actual_lifetimes {
            return;
        }
        if actual_lifetimes == 0 && !lifetime_elidable(db, type_) {
            self.add_to_holder(db, type_, None, RsDiagnosticKind::MissingLifetimeSpecifier);
        } else if actual_lifetimes > 0 {
            self.add_to_holder(
                db,
                type_,
                None,
                RsDiagnosticKind::WrongNumberOfLifetimeArguments {
                    expected_lifetimes,
                    actual_lifetimes,
                },
            );
        }
    }

    fn visit_ref_like_type(&mut self, db: &RoverDb, type_: &PsiNode<RsRefLikeType>) {
        let node = type_.syntax_node(db);
        if node.mul().is_none() && !lifetime_elidable(db, type_) && type_.lifetime(db).is_none() {
            self.add_to_holder(
                db,
                type_,
                node.and().as_ref(),
                RsDiagnosticKind::MissingLifetimeSpecifier,
            );
        }
    }

    fn visit_function(&mut self, db: &RoverDb, function: &PsiNode<RsFunction>) {
        // https://doc.rust-lang.org/book/ch10-03-lifetime-syntax.html#lifetime-elision
        if !function.has_missing_lifetimes(db) {
            return;
        }
        let Some(ret_type) = function.ret_type(db) else {
            return;
        };

        // Skipping `Fn(...) -> ...` and `fn(...) -> ...`
        let mut ref_like_types = Vec::new();
        collect_ref_like_types(&ret_type.syntax(db), &mut ref_like_types);
        for type_ in ref_like_types {
            let Some(and) = type_.and() else {
                continue;
            };
            if type_.lifetime().is_some() {
                continue;
            }
            self.add_to_holder(
                db,
                &PsiNode::new(type_),
                Some(&and),
                RsDiagnosticKind::MissingLifetimeSpecifier,
            );
        }
    }

    /// Reports the diagnostic on `token` of `owner`, or on `owner` itself if there is no token.
    fn add_to_holder(
        &mut self,
        db: &RoverDb,
        owner: &impl PsiElement,
        token: Option<&SyntaxToken>,
        kind: RsDiagnosticKind,
    ) {
        let (key, range_in_element) = match token {
            Some(token) => (
                NodeKey::new(
                    token.tree_id(),
                    SyntaxNodePtr {
                        raw_kind: token.kind(),
                        range: token.text_range(),
                    },
                ),
                token
                    .text_range()
                    .relative_to(owner.text_range())
                    .unwrap_or_else(|| TextRange::up_to(owner.text_range().len())),
            ),
            None => (owner.node_key(), TextRange::up_to(owner.text_range().len())),
        };
        let prepared = RsDiagnostic::new(key, kind).prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };
        self.holder.register_problem_with_highlight_type_and_range(
            db,
            owner,
            prepared.full_description(),
            highlight_type,
            range_in_element,
            Vec::new(),
        );
    }
}

fn lifetime_elidable(db: &RoverDb, type_: &impl PsiElement) -> bool {
    type_
        .psi()
        .cast::<RsTypeReference>()
        .is_some_and(|type_| type_.lifetime_elidable(db))
}

/// Collects the reference types below `node` in the pre-order, not looking into function
/// pointer types and into paths of `Fn` traits.
fn collect_ref_like_types(node: &SyntaxNode, result: &mut Vec<RsRefLikeType>) {
    for child in node.children() {
        if let Some(type_) = RsRefLikeType::cast(child.clone()) {
            result.push(type_);
        }
        let can_go_inside = if RsFnPointerType::can_cast(child.kind()) {
            false
        } else if let Some(path) = RsPath::cast(child.clone()) {
            path.value_parameter_list().is_none()
        } else {
            true
        };
        if can_go_inside {
            collect_ref_like_types(&child, result);
        }
    }
}
