//! Structural search and replace.

use lsp::{Range, TextDocumentIdentifier, Uri};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrTemplate {
    pub id: String,
    pub name: String,
    pub search_pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace_pattern: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrPredefinedResult {
    #[serde(default)]
    pub templates: Vec<SsrTemplate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SsrScope {
    Workspace,
    CurrentFile,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrSearchParams {
    pub search_pattern: String,
    pub scope: SsrScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_document: Option<TextDocumentIdentifier>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrMatch {
    pub id: String,
    pub uri: Uri,
    pub range: Range,
    pub preview_line: String,
    pub line_number: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrSearchResult {
    #[serde(default)]
    pub matches: Vec<SsrMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrReplaceParams {
    pub search_pattern: String,
    pub replace_pattern: String,
    pub match_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SsrReplaceResult {
    pub replaced_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}
