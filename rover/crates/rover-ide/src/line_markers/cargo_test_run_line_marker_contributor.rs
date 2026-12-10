//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/CargoTestRunLineMarkerContributor.kt

use rover_core::doc::psi::{RsDocCodeFence, RsDocCodeFenceExt, RsDocCodeFenceStartEnd};
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsNameIdentifierOwner};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding,
    RsMacroCall, RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsPath, RsSelfParameter,
    RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::line_markers::{ExecutorAction, RunLineMarkerIcon, RunLineMarkerInfo};
use crate::runconfig::command::{CargoExecutableRunConfigurationProducer, ContextElement};
use crate::runconfig::test::{
    CargoBenchRunConfigurationProducer, CargoTestRunConfigurationProducer,
    CargoTestRunConfigurationProducerBase, CargoTestRunConfigurationProducerExt,
    expanded_test_functions, is_item_macro_call,
};

/// Provides run gutter icons for tests, benchmarks and doctests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CargoTestRunLineMarkerContributor;

impl CargoTestRunLineMarkerContributor {
    pub fn get_info(&self, db: &RoverDb, element: &SyntaxElement) -> Option<RunLineMarkerInfo> {
        let target: PsiNode<RsNode> = match element.kind() {
            kind if kind == SyntaxKind::DOC_DATA.raw() => {
                let parent = PsiNode::<RsNode>::new(RsNode::from(element.parent()?));
                let parent = parent.cast::<RsDocCodeFenceStartEnd>()?;
                let fence = parent.parent(db)?.cast::<RsDocCodeFence>()?;
                if fence.start(db) != parent {
                    return None;
                }
                fence.upcast()
            }
            kind if kind == SyntaxKind::IDENTIFIER.raw() => {
                let parent = PsiNode::<RsNode>::new(RsNode::from(element.parent()?));
                if let Some(macro_call) = test_macro_call_of_path(db, &parent) {
                    macro_call.upcast()
                } else {
                    let name_identifier = name_identifier_of_owner(db, &parent)?;
                    if !matches!(element, SyntaxElement::Token(token) if *token == name_identifier)
                    {
                        return None;
                    }
                    if let Some(function) = parent.cast::<RsFunction>()
                        && CargoExecutableRunConfigurationProducer::is_main_function(db, &function)
                    {
                        return None;
                    }
                    parent
                }
            }
            _ => return None,
        };

        let elements = [ContextElement::Node(target)];
        let state = CargoTestRunConfigurationProducer::new()
            .find_test_config(db, &elements, false)
            .or_else(|| {
                CargoBenchRunConfigurationProducer::new().find_test_config(db, &elements, false)
            })?;
        let icon = if state.command_name() == "test" {
            state
                .source_element()
                .as_element()
                .and_then(|source_element| Self::get_test_state_icon(db, source_element))
        } else {
            Some(RunLineMarkerIcon::Run)
        };
        Some(RunLineMarkerInfo {
            icon,
            tooltip: state.configuration_name(db),
            actions: ExecutorAction::get_actions(1),
        })
    }

    /// The icon showing the result of the last run of the test `source_element` is the
    /// source of: a qualified named element or a doc code fence.
    pub fn get_test_state_icon(
        db: &RoverDb,
        source_element: &PsiNode<RsNode>,
    ) -> Option<RunLineMarkerIcon> {
        if AnyRsQualifiedNamedElement::from_psi_node(source_element.clone()).is_none()
            && source_element.cast::<RsMacroCall>().is_none()
        {
            source_element
                .cast::<RsDocCodeFence>()?
                .get_doctest_ctx(db)?;
        }
        Some(RunLineMarkerIcon::Test)
    }
}

/// The item macro call `path` is the path of, if the call expands to tests.
fn test_macro_call_of_path(db: &RoverDb, path: &PsiNode<RsNode>) -> Option<PsiNode<RsMacroCall>> {
    path.cast::<RsPath>()?;
    let macro_call = path.parent(db)?.cast::<RsMacroCall>()?;
    (is_item_macro_call(db, &macro_call) && !expanded_test_functions(db, &macro_call).is_empty())
        .then_some(macro_call)
}

fn name_identifier_of_owner(db: &RoverDb, node: &PsiNode<RsNode>) -> Option<SyntaxToken> {
    macro_rules! name_identifier_owners {
        ($($ty:ty),+ $(,)?) => {
            $(
                if let Some(owner) = node.cast::<$ty>() {
                    return owner.name_identifier(db);
                }
            )+
        };
    }
    name_identifier_owners!(
        RsLifetime,
        RsSelfParameter,
        RsLifetimeParameter,
        RsTypeParameter,
        RsConstParameter,
        RsFunction,
        RsPatBinding,
        RsConstant,
        RsAlias,
        RsExternCrateItem,
        RsModItem,
        RsModDeclItem,
        RsStructItem,
        RsEnumItem,
        RsEnumVariant,
        RsNamedFieldDecl,
        RsTraitItem,
        RsTraitAlias,
        RsTypeAlias,
        RsLabelDecl,
        RsMacro,
        RsMacroBinding,
        RsMacro2,
    );
    None
}
