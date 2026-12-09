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
