//! Server-to-client notifications and the flycheck notifications sent to the server.

use lsp::{Range, TextDocumentIdentifier, Uri};
use serde::{Deserialize, Serialize};

use super::LinterTool;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectsChangedParams {
    pub project_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BannerKind {
    NoCargoProjects,
    FileNotInCargoProject,
    NoRustToolchain,
    NoAttachedStdlib,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannerInfo {
    pub kind: BannerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<Uri>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannerStateParams {
    #[serde(default)]
    pub banners: Vec<BannerInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterStatusParams {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
    pub in_progress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
    #[serde(default)]
    pub slow_run_warning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SuggestedRefactoringKind {
    Rename,
    ChangeSignature,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewParameter {
    pub name: String,
    pub ty: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SuggestedRefactoringUpdate {
    Suggested(SuggestedRefactoring),
    Cleared(SuggestedRefactoringCleared),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoring {
    pub uri: Uri,
    pub range: Range,
    pub id: String,
    pub kind: SuggestedRefactoringKind,
    pub label: String,
    pub old_signature: String,
    pub new_signature: String,
    #[serde(default)]
    pub new_parameters: Vec<NewParameter>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedRefactoringCleared {
    pub uri: Uri,
    pub cleared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsoleStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionFinished {
    pub success: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleOutputParams {
    pub session_id: String,
    pub stream: ConsoleStream,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_finished: Option<ExecutionFinished>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFlycheckParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_document: Option<TextDocumentIdentifier>,
}
