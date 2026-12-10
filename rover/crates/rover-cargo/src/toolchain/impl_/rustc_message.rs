//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/impl/RustcMessage.kt

use rover_base::text::{LineColUtf16, LineIndex, TextRange, TextSize};
use serde::Deserialize;
use serde_json::Value;

use crate::project::workspace::PackageId;

use super::CargoMetadataTarget;

/// A `compiler-message` emitted by `cargo build --message-format=json`.
///
/// <https://docs.rs/cargo/0.33.0/cargo/util/machine_message/struct.FromCompiler.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoTopMessage {
    pub message: RustcMessage,
    pub package_id: String,
    pub reason: String,
    pub target: Target,
}

impl CargoTopMessage {
    pub fn from_json(json: &Value) -> Option<CargoTopMessage> {
        if json.get("reason").and_then(Value::as_str) != Some("compiler-message") {
            return None;
        }
        match CargoTopMessage::deserialize(json) {
            Ok(message) => Some(message),
            Err(error) => {
                tracing::error!("Failed to parse CargoTopMessage from {json}: {error}");
                None
            }
        }
    }
}

/// <https://doc.rust-lang.org/nightly/nightly-rustc/rustc_errors/json/struct.Diagnostic.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RustcMessage {
    #[serde(default)]
    pub children: Vec<RustcMessage>,
    pub code: Option<ErrorCode>,
    pub level: String,
    pub message: String,
    pub rendered: Option<String>,
    #[serde(default)]
    pub spans: Vec<RustcSpan>,
}

impl RustcMessage {
    /// The primary span, followed through macro expansions up to the outermost call site.
    pub fn main_span(&self) -> Option<&RustcSpan> {
        let valid_span = self
            .spans
            .iter()
            .filter(|span| span.is_valid())
            .find(|span| span.is_primary)?;
        let mut span = valid_span;
        while let Some(expansion) = &span.expansion {
            span = &expansion.span;
        }
        (span.is_valid() && !span.file_name.starts_with('<')).then_some(span)
    }

    /// The suggestions of the message and of its children, in order. A suggestion applies all
    /// the replacements suggested by one message at once (multipart suggestions), except that
    /// overlapping replacements are alternatives, each a suggestion of its own.
    pub fn suggestions(&self) -> Vec<RustcSuggestion> {
        let mut suggestions = Vec::new();
        self.collect_suggestions(&mut suggestions);
        suggestions
    }

    fn collect_suggestions(&self, suggestions: &mut Vec<RustcSuggestion>) {
        let replacements: Vec<(RustcReplacement, Applicability)> = self
            .spans
            .iter()
            .filter_map(|span| {
                let replacement = RustcReplacement::from_span(span)?;
                let applicability = span
                    .suggestion_applicability
                    .unwrap_or(Applicability::Unspecified);
                Some((replacement, applicability))
            })
            .collect();
        let are_alternatives = replacements
            .iter()
            .enumerate()
            .any(|(index, (a, _))| replacements[index + 1..].iter().any(|(b, _)| a.overlaps(b)));
        if are_alternatives {
            suggestions.extend(
                replacements
                    .into_iter()
                    .map(|(replacement, applicability)| RustcSuggestion {
                        message: self.message.clone(),
                        applicability,
                        replacements: vec![replacement],
                    }),
            );
        } else if !replacements.is_empty() {
            let applicability = replacements
                .iter()
                .map(|(_, applicability)| *applicability)
                .max_by_key(|it| it.rank())
                .unwrap_or(Applicability::Unspecified);
            suggestions.push(RustcSuggestion {
                message: self.message.clone(),
                applicability,
                replacements: replacements.into_iter().map(|(it, _)| it).collect(),
            });
        }
        for child in &self.children {
            child.collect_suggestions(suggestions);
        }
    }

    /// All the machine-applicable suggestions of the message merged into one, the way
    /// `cargo fix` applies them: a suggestion overlapping an earlier one is skipped. `None`
    /// unless at least two suggestions are merged.
    pub fn machine_applicable_suggestion(&self) -> Option<RustcSuggestion> {
        let mut merged: Vec<RustcSuggestion> = Vec::new();
        for suggestion in self.suggestions() {
            if suggestion.applicability != Applicability::MachineApplicable {
                continue;
            }
            let overlaps = merged.iter().any(|it| {
                it.replacements
                    .iter()
                    .any(|a| suggestion.replacements.iter().any(|b| a.overlaps(b)))
            });
            if !overlaps && !merged.contains(&suggestion) {
                merged.push(suggestion);
            }
        }
        if merged.len() < 2 {
            return None;
        }
        Some(RustcSuggestion {
            message: self.message.clone(),
            applicability: Applicability::MachineApplicable,
            replacements: merged.into_iter().flat_map(|it| it.replacements).collect(),
        })
    }
}

/// A change suggested by the compiler: all its replacements must be applied together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustcSuggestion {
    pub message: String,
    /// The least certain applicability of the replacements.
    pub applicability: Applicability,
    pub replacements: Vec<RustcReplacement>,
}

/// The replacement of the bytes `byte_start..byte_end` of a file with `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustcReplacement {
    /// Relative to the working directory of Cargo, or absolute.
    pub file_name: String,
    pub byte_start: u32,
    pub byte_end: u32,
    pub text: String,
}

impl RustcReplacement {
    /// The replacement suggested by `span`, if it suggests one in a real file.
    fn from_span(span: &RustcSpan) -> Option<RustcReplacement> {
        let text = span.suggested_replacement.as_ref()?;
        if !span.is_valid() || span.byte_end < span.byte_start || span.file_name.starts_with('<') {
            return None;
        }
        Some(RustcReplacement {
            file_name: span.file_name.clone(),
            byte_start: span.byte_start,
            byte_end: span.byte_end,
            text: text.clone(),
        })
    }

    /// Whether both replacements change the same text: their ranges intersect, or they insert
    /// at the same place. An insertion at the boundary of a replaced range does not overlap it.
    pub fn overlaps(&self, other: &RustcReplacement) -> bool {
        if self.file_name != other.file_name {
            return false;
        }
        let (a, b) = (
            self.byte_start..self.byte_end,
            other.byte_start..other.byte_end,
        );
        match (a.is_empty(), b.is_empty()) {
            (true, true) => a.start == b.start,
            (true, false) => b.start < a.start && a.start < b.end,
            (false, true) => a.start < b.start && b.start < a.end,
            (false, false) => a.start < b.end && b.start < a.end,
        }
    }
}

/// <https://doc.rust-lang.org/nightly/nightly-rustc/rustc_errors/json/struct.DiagnosticCode.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ErrorCode {
    pub code: String,
    pub explanation: Option<String>,
}

/// <https://doc.rust-lang.org/nightly/nightly-rustc/rustc_errors/json/struct.DiagnosticSpan.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RustcSpan {
    pub file_name: String,
    pub byte_start: u32,
    pub byte_end: u32,
    pub line_start: u32,
    pub line_end: u32,
    pub column_start: u32,
    pub column_end: u32,
    pub is_primary: bool,
    #[serde(default)]
    pub text: Vec<RustcText>,
    pub label: Option<String>,
    pub suggested_replacement: Option<String>,
    pub suggestion_applicability: Option<Applicability>,
    pub expansion: Option<Box<Expansion>>,
}

impl RustcSpan {
    pub fn is_valid(&self) -> bool {
        self.line_end > self.line_start
            || (self.line_end == self.line_start && self.column_end >= self.column_start)
    }

    /// The range of the span in a document. Lines and columns are one-based; columns count
    /// UTF-16 code units.
    pub fn to_text_range(&self, line_index: &LineIndex) -> Option<TextRange> {
        let start_offset = RustcSpan::to_offset(line_index, self.line_start, self.column_start)?;
        let end_offset = RustcSpan::to_offset(line_index, self.line_end, self.column_end)?;
        (start_offset < end_offset).then(|| TextRange::new(start_offset, end_offset))
    }

    pub fn to_offset(line_index: &LineIndex, line: u32, column: u32) -> Option<TextSize> {
        let line = line.checked_sub(1)?;
        let column = column.checked_sub(1)?;
        let line_start = line_index.line_range(line)?.start();
        let column = line_index.to_utf8(LineColUtf16 { line, col: column }).col;
        let offset = line_start.checked_add(TextSize::new(column))?;
        (offset <= line_index.len()).then_some(offset)
    }
}

/// <https://doc.rust-lang.org/nightly/nightly-rustc/rustc_errors/json/struct.DiagnosticSpanMacroExpansion.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Expansion {
    pub def_site_span: Option<RustcSpan>,
    pub macro_decl_name: String,
    pub span: RustcSpan,
}

/// <https://doc.rust-lang.org/nightly/nightly-rustc/rustc_errors/json/struct.DiagnosticSpanLine.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RustcText {
    pub highlight_end: u32,
    pub highlight_start: u32,
    pub text: Option<String>,
}

/// <https://docs.rs/cargo/0.33.0/cargo/core/manifest/struct.Target.html>
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Target {
    #[serde(default)]
    pub crate_types: Vec<String>,
    #[serde(default)]
    pub kind: Vec<String>,
    pub name: String,
    pub src_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum Applicability {
    MachineApplicable,
    MaybeIncorrect,
    HasPlaceholders,
    Unspecified,
}

impl Applicability {
    /// The position in the declaration order of rustc: the more certain, the lower.
    pub fn rank(self) -> u8 {
        match self {
            Applicability::MachineApplicable => 0,
            Applicability::MaybeIncorrect => 1,
            Applicability::HasPlaceholders => 2,
            Applicability::Unspecified => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompilerMessage {
    BuildScript(BuildScriptMessage),
    CompilerArtifact(CompilerArtifactMessage),
}

impl CompilerMessage {
    pub fn package_id(&self) -> &PackageId {
        match self {
            CompilerMessage::BuildScript(message) => &message.package_id,
            CompilerMessage::CompilerArtifact(message) => &message.package_id,
        }
    }

    pub fn convert_paths(&self, converter: impl Fn(&str) -> String) -> CompilerMessage {
        match self {
            CompilerMessage::BuildScript(message) => {
                CompilerMessage::BuildScript(message.convert_paths(converter))
            }
            CompilerMessage::CompilerArtifact(message) => {
                CompilerMessage::CompilerArtifact(message.convert_paths(converter))
            }
        }
    }

    pub fn from_json(json: &Value) -> Option<CompilerMessage> {
        let reason = json.get("reason")?.as_str()?;
        let message = match reason {
            BuildScriptMessage::REASON => {
                BuildScriptMessage::deserialize(json).map(CompilerMessage::BuildScript)
            }
            CompilerArtifactMessage::REASON => {
                CompilerArtifactMessage::deserialize(json).map(CompilerMessage::CompilerArtifact)
            }
            _ => return None,
        };
        message
            .inspect_err(|error| tracing::warn!("Failed to parse compiler message {json}: {error}"))
            .ok()
    }
}

/// The result of a build script execution.
///
/// See [machine_message.rs](https://github.com/rust-lang/cargo/blob/f0f73f04d104b67f982c3e24f074f48308c0afd0/src/cargo/util/machine_message.rs#L62-L70).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BuildScriptMessage {
    pub package_id: PackageId,
    #[serde(default)]
    pub cfgs: Vec<String>,
    #[serde(default)]
    pub env: Vec<Vec<String>>,
    pub out_dir: Option<String>,
}

impl BuildScriptMessage {
    pub const REASON: &str = "build-script-executed";

    pub fn convert_paths(&self, converter: impl Fn(&str) -> String) -> BuildScriptMessage {
        BuildScriptMessage {
            out_dir: self.out_dir.as_deref().map(converter),
            ..self.clone()
        }
    }
}

/// A compiled artifact.
///
/// See [machine_message.rs](https://github.com/rust-lang/cargo/blob/f0f73f04d104b67f982c3e24f074f48308c0afd0/src/cargo/util/machine_message.rs#L33-L42).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CompilerArtifactMessage {
    pub package_id: PackageId,
    pub target: CargoMetadataTarget,
    pub profile: Profile,
    #[serde(default)]
    pub filenames: Vec<String>,
    pub executable: Option<String>,
}

impl CompilerArtifactMessage {
    pub const REASON: &str = "compiler-artifact";

    pub fn executables(&self) -> Vec<&str> {
        match &self.executable {
            Some(executable) => vec![executable.as_str()],
            // `.dSYM` and `.pdb` files are binaries, but they must not be used to start a debug
            // session (Cargo 0.34.0 doesn't report `executable`)
            None => self
                .filenames
                .iter()
                .map(String::as_str)
                .filter(|it| !it.ends_with(".dSYM") && !it.ends_with(".pdb"))
                .collect(),
        }
    }

    pub fn convert_paths(&self, converter: impl Fn(&str) -> String) -> CompilerArtifactMessage {
        CompilerArtifactMessage {
            package_id: self.package_id.clone(),
            target: self.target.convert_paths(&converter),
            profile: self.profile.clone(),
            filenames: self.filenames.iter().map(|it| converter(it)).collect(),
            executable: self.executable.as_deref().map(&converter),
        }
    }

    pub fn from_json(json: &Value) -> Option<CompilerArtifactMessage> {
        if json.get("reason").and_then(Value::as_str) != Some(CompilerArtifactMessage::REASON) {
            return None;
        }
        CompilerArtifactMessage::deserialize(json)
            .inspect_err(|error| {
                tracing::warn!("Failed to parse compiler artifact {json}: {error}")
            })
            .ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Profile {
    pub test: bool,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn span_json(line_start: u32, column_start: u32, line_end: u32, column_end: u32) -> Value {
        json!({
            "file_name": "src/main.rs",
            "byte_start": 0,
            "byte_end": 0,
            "line_start": line_start,
            "line_end": line_end,
            "column_start": column_start,
            "column_end": column_end,
            "is_primary": true,
            "text": [],
            "label": null,
            "suggested_replacement": null,
            "suggestion_applicability": "MachineApplicable",
            "expansion": null
        })
    }

    fn replacement_span(byte_start: u32, byte_end: u32, text: &str, applicability: &str) -> Value {
        let mut span = span_json(1, byte_start + 1, 1, byte_end + 1);
        span["byte_start"] = json!(byte_start);
        span["byte_end"] = json!(byte_end);
        span["suggested_replacement"] = json!(text);
        span["suggestion_applicability"] = json!(applicability);
        span
    }

    fn message(message: &str, spans: Vec<Value>, children: Vec<Value>) -> Value {
        json!({
            "message": message,
            "code": null,
            "level": "help",
            "spans": spans,
            "children": children,
            "rendered": null,
        })
    }

    fn replacement(byte_start: u32, byte_end: u32, text: &str) -> RustcReplacement {
        RustcReplacement {
            file_name: "src/main.rs".to_owned(),
            byte_start,
            byte_end,
            text: text.to_owned(),
        }
    }

    #[test]
    fn multipart_suggestions() {
        let json = message(
            "mismatched types",
            vec![span_json(1, 1, 1, 2)],
            vec![
                message(
                    "use a lifetime",
                    vec![
                        replacement_span(3, 3, "<'a>", "MachineApplicable"),
                        replacement_span(10, 11, "&'a T", "MaybeIncorrect"),
                    ],
                    Vec::new(),
                ),
                message(
                    "consider importing one of these",
                    vec![
                        replacement_span(0, 0, "use a::A;\n", "MaybeIncorrect"),
                        replacement_span(0, 0, "use b::A;\n", "MaybeIncorrect"),
                    ],
                    Vec::new(),
                ),
            ],
        );
        let message = RustcMessage::deserialize(&json).unwrap();
        assert_eq!(
            message.suggestions(),
            [
                RustcSuggestion {
                    message: "use a lifetime".to_owned(),
                    applicability: Applicability::MaybeIncorrect,
                    replacements: vec![replacement(3, 3, "<'a>"), replacement(10, 11, "&'a T")],
                },
                RustcSuggestion {
                    message: "consider importing one of these".to_owned(),
                    applicability: Applicability::MaybeIncorrect,
                    replacements: vec![replacement(0, 0, "use a::A;\n")],
                },
                RustcSuggestion {
                    message: "consider importing one of these".to_owned(),
                    applicability: Applicability::MaybeIncorrect,
                    replacements: vec![replacement(0, 0, "use b::A;\n")],
                },
            ]
        );
        assert_eq!(message.machine_applicable_suggestion(), None);
    }

    #[test]
    fn machine_applicable_suggestions_are_merged() {
        let json = message(
            "unused imports",
            vec![span_json(1, 1, 1, 2)],
            vec![
                message(
                    "remove the unused imports",
                    vec![
                        replacement_span(4, 9, "", "MachineApplicable"),
                        replacement_span(12, 15, "", "MachineApplicable"),
                    ],
                    Vec::new(),
                ),
                message(
                    "overlapping",
                    vec![replacement_span(5, 6, "x", "MachineApplicable")],
                    Vec::new(),
                ),
                message(
                    "maybe",
                    vec![replacement_span(20, 21, "y", "MaybeIncorrect")],
                    Vec::new(),
                ),
                message(
                    "add a semicolon",
                    vec![replacement_span(30, 30, ";", "MachineApplicable")],
                    Vec::new(),
                ),
            ],
        );
        let message = RustcMessage::deserialize(&json).unwrap();
        assert_eq!(message.suggestions().len(), 4);
        assert_eq!(
            message.machine_applicable_suggestion(),
            Some(RustcSuggestion {
                message: "unused imports".to_owned(),
                applicability: Applicability::MachineApplicable,
                replacements: vec![
                    replacement(4, 9, ""),
                    replacement(12, 15, ""),
                    replacement(30, 30, ";"),
                ],
            })
        );
    }

    #[test]
    fn replacement_overlaps() {
        assert!(replacement(1, 4, "").overlaps(&replacement(3, 5, "")));
        assert!(!replacement(1, 3, "").overlaps(&replacement(3, 5, "")));
        assert!(replacement(2, 2, "a").overlaps(&replacement(2, 2, "b")));
        assert!(replacement(2, 2, "a").overlaps(&replacement(1, 3, "")));
        assert!(!replacement(3, 3, "a").overlaps(&replacement(1, 3, "")));
        let other_file = RustcReplacement {
            file_name: "src/lib.rs".to_owned(),
            ..replacement(1, 4, "")
        };
        assert!(!replacement(1, 4, "").overlaps(&other_file));
    }

    #[test]
    fn parse_top_message() {
        let mut expanded_span = span_json(1, 1, 1, 5);
        expanded_span["expansion"] = json!({
            "def_site_span": null,
            "macro_decl_name": "foo!",
            "span": span_json(2, 1, 2, 4),
        });
        let json = json!({
            "reason": "compiler-message",
            "package_id": "foo 0.1.0",
            "target": {"crate_types": ["bin"], "kind": ["bin"], "name": "foo", "src_path": "/foo/src/main.rs"},
            "message": {
                "children": [],
                "code": {"code": "E0425", "explanation": null},
                "level": "error",
                "message": "cannot find value",
                "rendered": "error",
                "spans": [span_json(3, 5, 3, 1), expanded_span]
            }
        });
        let message = CargoTopMessage::from_json(&json).unwrap();
        assert_eq!(message.package_id, "foo 0.1.0");
        assert_eq!(message.message.code.as_ref().unwrap().code, "E0425");
        let first = &message.message.spans[0];
        assert!(!first.is_valid());
        assert_eq!(
            first.suggestion_applicability,
            Some(Applicability::MachineApplicable)
        );
        let main_span = message.message.main_span().unwrap();
        assert_eq!((main_span.line_start, main_span.column_end), (2, 4));

        assert_eq!(
            CargoTopMessage::from_json(&json!({"reason": "build-finished"})),
            None
        );
    }

    #[test]
    fn span_text_range() {
        let line_index = LineIndex::new("fn main() {\n    föo();\n}");
        let span: RustcSpan = serde_json::from_value(span_json(2, 5, 2, 8)).unwrap();
        let range = span.to_text_range(&line_index).unwrap();
        assert_eq!(range, TextRange::new(TextSize::new(16), TextSize::new(20)));

        let empty: RustcSpan = serde_json::from_value(span_json(2, 5, 2, 5)).unwrap();
        assert_eq!(empty.to_text_range(&line_index), None);
        assert_eq!(RustcSpan::to_offset(&line_index, 4, 1), None);
        assert_eq!(RustcSpan::to_offset(&line_index, 3, 3), None);
    }

    #[test]
    fn parse_compiler_messages() {
        let build_script = json!({
            "reason": "build-script-executed",
            "package_id": "foo 0.1.0",
            "linked_libs": [],
            "cfgs": ["foo", "bar=\"baz\""],
            "env": [["KEY", "VALUE"]],
            "out_dir": "/target/out"
        });
        let message = CompilerMessage::from_json(&build_script).unwrap();
        assert_eq!(message.package_id(), "foo 0.1.0");
        let converted = message.convert_paths(|path| format!("/remote{path}"));
        let CompilerMessage::BuildScript(converted) = converted else {
            panic!("expected a build script message");
        };
        assert_eq!(converted.out_dir.as_deref(), Some("/remote/target/out"));
        assert_eq!(
            converted.env,
            vec![vec!["KEY".to_owned(), "VALUE".to_owned()]]
        );

        let artifact = json!({
            "reason": "compiler-artifact",
            "package_id": "foo 0.1.0",
            "target": {
                "kind": ["bin"],
                "crate_types": ["bin"],
                "name": "foo",
                "src_path": "/foo/src/main.rs",
                "edition": "2021",
                "doctest": false
            },
            "profile": {"test": false},
            "filenames": ["/target/foo", "/target/foo.pdb"],
            "executable": null
        });
        let message = CompilerArtifactMessage::from_json(&artifact).unwrap();
        assert_eq!(message.executables(), vec!["/target/foo"]);
        assert!(matches!(
            CompilerMessage::from_json(&artifact),
            Some(CompilerMessage::CompilerArtifact(_))
        ));
        assert_eq!(
            CompilerMessage::from_json(&json!({"reason": "build-finished"})),
            None
        );
    }
}
