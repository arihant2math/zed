//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringStateChanges.kt

use std::any::Any;

use rover_base::text::TextRange;
use std::sync::Arc;

use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{RsFunctionExt, RsNamedElement};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsPat};

use crate::framework::suggested_refactoring::{
    Parameter, ParameterAdditionalData, ParameterId, Signature, SignatureAdditionalData,
    SuggestedRefactoringState, SuggestedRefactoringStateChanges, SuggestedRefactoringSupport,
};
use crate::refactoring::suggested::RsSuggestedRefactoringSupport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsSignatureAdditionalData {
    pub is_function: bool,
}

impl SignatureAdditionalData for RsSignatureAdditionalData {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_dyn(&self, other: &dyn SignatureAdditionalData) -> bool {
        other
            .as_any()
            .downcast_ref::<RsSignatureAdditionalData>()
            .is_some_and(|other| self == other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsParameterAdditionalData {
    pub is_pat_ident: bool,
}

impl ParameterAdditionalData for RsParameterAdditionalData {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_dyn(&self, other: &dyn ParameterAdditionalData) -> bool {
        other
            .as_any()
            .downcast_ref::<RsParameterAdditionalData>()
            .is_some_and(|other| self == other)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsSuggestedRefactoringStateChanges {
    support: RsSuggestedRefactoringSupport,
}

impl RsSuggestedRefactoringStateChanges {
    pub fn new(support: RsSuggestedRefactoringSupport) -> RsSuggestedRefactoringStateChanges {
        RsSuggestedRefactoringStateChanges { support }
    }
}

impl SuggestedRefactoringStateChanges for RsSuggestedRefactoringStateChanges {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport {
        &self.support
    }

    fn parameter_marker_ranges(
        &self,
        db: &RoverDb,
        anchor: &PsiNode<RsNode>,
    ) -> Vec<Option<TextRange>> {
        let Some(function) = anchor.cast::<RsFunction>() else {
            return Vec::new();
        };
        function
            .raw_value_parameters(db)
            .iter()
            .filter_map(|parameter| {
                parameter
                    .syntax(db)
                    .children_with_tokens()
                    .find(|child| child.kind() == SyntaxKind::COLON.raw())
                    .map(|colon| Some(colon.text_range()))
            })
            .collect()
    }

    fn signature(
        &self,
        db: &RoverDb,
        anchor: &PsiNode<RsNode>,
        prev_state: Option<&SuggestedRefactoringState>,
    ) -> Option<Signature> {
        let Some(function) = anchor.cast::<RsFunction>() else {
            let name = AnyRsNamedElement::from_psi_node(anchor.clone())?.name(db)?;
            return Signature::create(
                name.into(),
                None,
                Vec::new(),
                Some(Arc::new(RsSignatureAdditionalData { is_function: false })),
            );
        };

        let name = function.name(db)?;
        let return_type = function
            .syntax_node(db)
            .ret_type()
            .map(|ret_type| ret_type.syntax().text().to_string());

        let mut parameters = Vec::new();
        for parameter in function.raw_value_parameters(db) {
            let parameter = parameter.syntax_node(db);
            // Ignore signatures with invalid parameters
            let (Some(pat), Some(type_reference)) = (parameter.pat(), parameter.type_reference())
            else {
                return None;
            };
            parameters.push(Parameter {
                id: ParameterId::fresh(),
                name: pat.syntax().text().to_string(),
                type_: type_reference.syntax().text().to_string(),
                additional_data: Some(Arc::new(RsParameterAdditionalData {
                    is_pat_ident: matches!(pat, RsPat::PatIdent(_)),
                })),
            });
        }

        let signature = Signature::create(
            name.into(),
            return_type,
            parameters,
            Some(Arc::new(RsSignatureAdditionalData { is_function: true })),
        )?;
        Some(match prev_state {
            None => signature,
            Some(prev_state) => {
                self.match_parameters_with_prev_state(db, &signature, anchor, prev_state)
            }
        })
    }
}
