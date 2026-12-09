//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/CargoExecutableRunLineMarkerContributor.kt

use rover_base::openapiext::is_unit_test_mode;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::runconfig::command::{
    CargoExecutableRunConfigurationProducer, CargoRunConfigurationProducer,
    CompositeCargoRunConfigurationProducer, ConfigurationContext, ContextElement, Location,
};

/// The executors that can run configurations, ordered like their actions in the context menu.
const EXECUTORS: [(&str, &str); 2] = [("Run", "Run"), ("Debug", "Debug")];

/// The longest configuration name shown in an action text.
const MAX_CONFIGURATION_NAME_LENGTH: usize = 30;

/// The icon of a run gutter marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunLineMarkerIcon {
    /// `AllIcons.RunConfigurations.TestState.Run`.
    Run,
    /// `CargoIcons.TEST`: no test result is known.
    Test,
    /// `CargoIcons.TEST_GREEN`.
    TestGreen,
    /// `CargoIcons.TEST_RED`.
    TestRed,
}

/// An action running a configuration with some executor, IntelliJ's `ExecutorAction`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExecutorAction {
    pub executor_id: SmolStr,
    pub order: u32,
}

impl ExecutorAction {
    /// The actions of the executors that can run configurations, starting from the one
    /// with the given order.
    pub fn get_actions(order: u32) -> Vec<ExecutorAction> {
        EXECUTORS
            .iter()
            .zip(0..)
            .filter(|(_, executor_order)| *executor_order >= order)
            .map(|((executor_id, _), order)| ExecutorAction {
                executor_id: SmolStr::new(executor_id),
                order,
            })
            .collect()
    }

    /// The presentable text of the action applied to `element`, if it is applicable.
    pub fn get_text(&self, db: &RoverDb, element: &SyntaxElement) -> Option<String> {
        let node = match element {
            SyntaxElement::Node(node) => node.clone(),
            SyntaxElement::Token(token) => token.parent()?,
        };
        let location = Location::from_psi_element(
            db,
            ContextElement::Node(PsiNode::<RsNode>::new(RsNode::from(node))),
        )?;
        let context = ConfigurationContext::new(db, Some(location), None, Vec::new());
        let configuration = CompositeCargoRunConfigurationProducer::new()
            .find_or_create_configuration_from_context(&context)?
            .configuration;

        let start_action_text = EXECUTORS
            .iter()
            .find(|(executor_id, _)| *executor_id == self.executor_id)
            .map_or(self.executor_id.as_str(), |(_, text)| text);
        let name = shorten_name(&configuration.name);
        Some(if name.is_empty() {
            start_action_text.to_owned()
        } else {
            format!("{start_action_text} '{name}'")
        })
    }
}

/// The result of a run line marker contributor, IntelliJ's `RunLineMarkerContributor.Info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLineMarkerInfo {
    pub icon: Option<RunLineMarkerIcon>,
    pub tooltip: String,
    pub actions: Vec<ExecutorAction>,
}

/// Provides a run gutter icon for the `main` function of a binary target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CargoExecutableRunLineMarkerContributor;

impl CargoExecutableRunLineMarkerContributor {
    pub fn get_info(&self, db: &RoverDb, element: &SyntaxElement) -> Option<RunLineMarkerInfo> {
        if element.kind() != SyntaxKind::IDENTIFIER.raw() {
            return None;
        }
        let parent = PsiNode::<RsNode>::new(RsNode::from(element.parent()?));
        let function = parent.cast::<RsFunction>()?;
        if !CargoExecutableRunConfigurationProducer::is_main_function(db, &function) {
            return None;
        }

        let actions = ExecutorAction::get_actions(0);
        let mut texts = actions
            .iter()
            .filter_map(|action| action.get_text(db, element));
        let tooltip = if is_unit_test_mode() {
            texts.next().unwrap_or_default()
        } else {
            texts.collect::<Vec<_>>().join("\n")
        };
        Some(RunLineMarkerInfo {
            icon: Some(RunLineMarkerIcon::Run),
            tooltip,
            actions,
        })
    }
}

fn shorten_name(name: &str) -> String {
    match name.char_indices().nth(MAX_CONFIGURATION_NAME_LENGTH) {
        Some((end, _)) => format!("{}...", &name[..end]),
        None => name.to_owned(),
    }
}
