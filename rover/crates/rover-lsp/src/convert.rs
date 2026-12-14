//! Conversions between the engine's types and `lsp-types`.
//!
//! LSP positions count UTF-16 code units; the engine works with UTF-8 byte offsets mapped
//! through each file's [`LineIndex`].

use std::sync::{Arc, LazyLock};

use anyhow::{Context, anyhow, bail};
use camino::Utf8PathBuf;
use lsp_types as lsp;
use rover_base::colors::RsColor;
use rover_base::icons::IconKind;
use rover_base::ids::FileId;
use rover_base::text::{LineColUtf16, LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, WorkspaceEdit};
use rover_ide::framework::{
    Annotation, CodeVisionEntry, FileRange, FoldingDescriptor, HighlightRange, HighlightSeverity,
    InlayHint, InlayHintKind, InlayHintPresentation, NavigationTarget, ParameterInfo,
    ProblemHighlightType, ReadWriteAccess, StructureViewElement, UsageInfo,
};
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashMap;

/// The source reported for diagnostics computed by the engine.
pub(crate) const DIAGNOSTIC_SOURCE: &str = "rover";

// Files

pub(crate) fn vfs_path(url: &lsp::Url) -> anyhow::Result<VfsPath> {
    match url.scheme() {
        "file" => {
            let path = url
                .to_file_path()
                .map_err(|()| anyhow!("invalid file URL: {url}"))?;
            let path = Utf8PathBuf::from_path_buf(path)
                .map_err(|path| anyhow!("non UTF-8 path: {}", path.display()))?;
            Ok(VfsPath::new_local(path))
        }
        "memory" => Ok(VfsPath::new_memory(url.path())),
        "macro" => Ok(VfsPath::new_macro(url.path())),
        scheme => bail!("unsupported URL scheme `{scheme}`: {url}"),
    }
}

pub(crate) fn url(path: &VfsPath) -> anyhow::Result<lsp::Url> {
    match path {
        VfsPath::Local(path) => {
            lsp::Url::from_file_path(path).map_err(|()| anyhow!("cannot convert {path} to a URL"))
        }
        VfsPath::Memory(_) | VfsPath::Macro(_) => {
            lsp::Url::parse(&path.url()).with_context(|| format!("cannot convert {path} to a URL"))
        }
    }
}

pub(crate) fn file_url(db: &RoverDb, file_id: FileId) -> anyhow::Result<lsp::Url> {
    let path = db
        .file_path(file_id)
        .ok_or_else(|| anyhow!("unknown file {file_id:?}"))?;
    url(&path)
}

pub(crate) fn file_id(db: &RoverDb, url: &lsp::Url) -> anyhow::Result<FileId> {
    let path = vfs_path(url)?;
    db.vfs()
        .file_id(&path)
        .ok_or_else(|| anyhow!("unknown file {url}"))
}

pub(crate) fn line_index(db: &RoverDb, file_id: FileId) -> anyhow::Result<Arc<LineIndex>> {
    db.line_index(file_id)
        .ok_or_else(|| anyhow!("file {file_id:?} has no text"))
}

// Positions

/// The offset of `position`. Following the LSP specification, a column past the end of its
/// line means the end of the line, and a line past the end of the text means the end of the text.
pub(crate) fn offset(line_index: &LineIndex, position: lsp::Position) -> TextSize {
    let Some(line_range) = line_index.line_range(position.line) else {
        return line_index.len();
    };
    let line_end = if position.line + 1 < line_index.line_count() {
        line_range.end() - TextSize::of("\n")
    } else {
        line_range.end()
    };
    let line_col = line_index.to_utf8(LineColUtf16 {
        line: position.line,
        col: position.character,
    });
    let offset = line_range
        .start()
        .checked_add(TextSize::new(line_col.col))
        .unwrap_or(line_end);
    offset.min(line_end)
}

pub(crate) fn text_range(line_index: &LineIndex, range: lsp::Range) -> anyhow::Result<TextRange> {
    let start = offset(line_index, range.start);
    let end = offset(line_index, range.end);
    TextRange::try_new(start, end).ok_or_else(|| anyhow!("invalid range {range:?}"))
}

pub(crate) fn position(line_index: &LineIndex, offset: TextSize) -> lsp::Position {
    let line_col = line_index
        .line_col_utf16(offset.min(line_index.len()))
        .expect("offsets up to the text length have a position");
    lsp::Position::new(line_col.line, line_col.col)
}

pub(crate) fn range(line_index: &LineIndex, range: TextRange) -> lsp::Range {
    lsp::Range::new(
        position(line_index, range.start()),
        position(line_index, range.end()),
    )
}

pub(crate) fn location(db: &RoverDb, file_range: FileRange) -> anyhow::Result<lsp::Location> {
    let line_index = line_index(db, file_range.file_id)?;
    Ok(lsp::Location::new(
        file_url(db, file_range.file_id)?,
        range(&line_index, file_range.range),
    ))
}

/// The length of `text` in UTF-16 code units.
fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

// Diagnostics

pub(crate) fn diagnostic_severity(severity: HighlightSeverity) -> Option<lsp::DiagnosticSeverity> {
    match severity {
        HighlightSeverity::Error => Some(lsp::DiagnosticSeverity::ERROR),
        HighlightSeverity::Warning => Some(lsp::DiagnosticSeverity::WARNING),
        HighlightSeverity::WeakWarning => Some(lsp::DiagnosticSeverity::INFORMATION),
        HighlightSeverity::Information => Some(lsp::DiagnosticSeverity::HINT),
        HighlightSeverity::TextAttributes => None,
    }
}

fn diagnostic_tags(
    highlight_type: Option<ProblemHighlightType>,
) -> Option<Vec<lsp::DiagnosticTag>> {
    match highlight_type? {
        ProblemHighlightType::LikeUnusedSymbol => Some(vec![lsp::DiagnosticTag::UNNECESSARY]),
        ProblemHighlightType::LikeDeprecated | ProblemHighlightType::LikeMarkedForRemoval => {
            Some(vec![lsp::DiagnosticTag::DEPRECATED])
        }
        _ => None,
    }
}

pub(crate) fn diagnostic_code(code: &str) -> (lsp::NumberOrString, Option<lsp::CodeDescription>) {
    let is_rustc_code = code.len() == 5
        && code.starts_with('E')
        && code[1..].bytes().all(|byte| byte.is_ascii_digit());
    let description = is_rustc_code
        .then(|| {
            lsp::Url::parse(&format!(
                "https://doc.rust-lang.org/error_codes/{code}.html"
            ))
            .ok()
        })
        .flatten()
        .map(|href| lsp::CodeDescription { href });
    (lsp::NumberOrString::String(code.to_owned()), description)
}

/// The diagnostic of an annotation, `None` for annotations that only highlight or only offer
/// fixes at the caret.
pub(crate) fn diagnostic(
    line_index: &LineIndex,
    annotation: &Annotation,
) -> Option<lsp::Diagnostic> {
    let message = annotation.message.as_deref()?;
    if message.is_empty() || annotation.highlight_kind == Some(ProblemHighlightType::Information) {
        return None;
    }
    let severity = diagnostic_severity(annotation.severity)?;
    let (code, code_description) = match annotation.error_code.as_deref() {
        Some(code) => {
            let (code, description) = diagnostic_code(code);
            (Some(code), description)
        }
        None => (None, None),
    };
    Some(lsp::Diagnostic {
        range: range(line_index, annotation.range),
        severity: Some(severity),
        code,
        code_description,
        source: Some(DIAGNOSTIC_SOURCE.to_owned()),
        message: message.to_owned(),
        related_information: None,
        tags: diagnostic_tags(annotation.highlight_kind),
        data: None,
    })
}

// Navigation

pub(crate) fn location_link(
    db: &RoverDb,
    origin_selection_range: Option<lsp::Range>,
    target: &NavigationTarget,
) -> anyhow::Result<lsp::LocationLink> {
    let line_index = line_index(db, target.file_id)?;
    let target_range = target.full_range;
    let selection = target
        .focus_range
        .filter(|focus| target_range.contains_range(*focus))
        .unwrap_or(target_range);
    Ok(lsp::LocationLink {
        origin_selection_range,
        target_uri: file_url(db, target.file_id)?,
        target_range: range(&line_index, target_range),
        target_selection_range: range(&line_index, selection),
    })
}

pub(crate) fn target_location(
    db: &RoverDb,
    target: &NavigationTarget,
) -> anyhow::Result<lsp::Location> {
    location(
        db,
        FileRange {
            file_id: target.file_id,
            range: target.focus_range.unwrap_or(target.full_range),
        },
    )
}

pub(crate) fn goto_response(
    db: &RoverDb,
    origin_selection_range: Option<lsp::Range>,
    targets: &[NavigationTarget],
    link_support: bool,
) -> anyhow::Result<lsp::GotoDefinitionResponse> {
    if link_support {
        let links = targets
            .iter()
            .map(|target| location_link(db, origin_selection_range, target))
            .collect::<anyhow::Result<_>>()?;
        Ok(lsp::GotoDefinitionResponse::Link(links))
    } else {
        let locations = targets
            .iter()
            .map(|target| target_location(db, target))
            .collect::<anyhow::Result<_>>()?;
        Ok(lsp::GotoDefinitionResponse::Array(locations))
    }
}

pub(crate) fn symbol_kind(kind: IconKind) -> lsp::SymbolKind {
    match kind {
        IconKind::Rust
        | IconKind::Cargo
        | IconKind::RustFile
        | IconKind::MainRs
        | IconKind::ModRs => lsp::SymbolKind::FILE,
        IconKind::Crate => lsp::SymbolKind::PACKAGE,
        IconKind::Module => lsp::SymbolKind::MODULE,
        IconKind::Trait => lsp::SymbolKind::INTERFACE,
        IconKind::Struct | IconKind::Union => lsp::SymbolKind::STRUCT,
        IconKind::Enum => lsp::SymbolKind::ENUM,
        IconKind::EnumVariant => lsp::SymbolKind::ENUM_MEMBER,
        IconKind::TypeAlias => lsp::SymbolKind::TYPE_PARAMETER,
        IconKind::Impl => lsp::SymbolKind::OBJECT,
        IconKind::Function | IconKind::RecursiveCall => lsp::SymbolKind::FUNCTION,
        IconKind::Method | IconKind::ImplementingMethod | IconKind::OverridingMethod => {
            lsp::SymbolKind::METHOD
        }
        IconKind::Macro | IconKind::Macro2 | IconKind::ProcMacro | IconKind::MacroExpansion => {
            lsp::SymbolKind::FUNCTION
        }
        IconKind::Constant => lsp::SymbolKind::CONSTANT,
        IconKind::MutStatic | IconKind::MutArgument | IconKind::MutBinding => {
            lsp::SymbolKind::VARIABLE
        }
        IconKind::Field => lsp::SymbolKind::FIELD,
        IconKind::Attribute => lsp::SymbolKind::PROPERTY,
        IconKind::FinalMark
        | IconKind::StaticMark
        | IconKind::TestMark
        | IconKind::DocsMark
        | IconKind::FeatureCheckedMark
        | IconKind::FeatureUncheckedMark
        | IconKind::FeaturesSettings
        | IconKind::VisibilitySort
        | IconKind::Implemented
        | IconKind::Repl
        | IconKind::CargoGenerate
        | IconKind::WasmPack
        | IconKind::Gear
        | IconKind::GearOff
        | IconKind::GearAnimated => lsp::SymbolKind::NULL,
    }
}

fn symbol_name(name: &str) -> String {
    if name.trim().is_empty() {
        "_".to_owned()
    } else {
        name.to_owned()
    }
}

pub(crate) fn document_symbol(
    line_index: &LineIndex,
    element: &StructureViewElement,
) -> lsp::DocumentSymbol {
    let full_range = element.range;
    let navigation_offset = if full_range.contains_inclusive(element.navigation_offset) {
        element.navigation_offset
    } else {
        full_range.start()
    };
    #[allow(deprecated)]
    lsp::DocumentSymbol {
        name: symbol_name(&element.presentable_text),
        detail: element.location_string.clone(),
        kind: element
            .icon
            .map_or(lsp::SymbolKind::NULL, |icon| symbol_kind(icon.kind)),
        tags: None,
        deprecated: None,
        range: range(line_index, full_range),
        selection_range: range(line_index, TextRange::empty(navigation_offset)),
        children: Some(
            element
                .children
                .iter()
                .map(|child| document_symbol(line_index, child))
                .collect(),
        ),
    }
}

pub(crate) fn workspace_symbol(
    db: &RoverDb,
    target: &NavigationTarget,
) -> anyhow::Result<lsp::WorkspaceSymbol> {
    Ok(lsp::WorkspaceSymbol {
        name: symbol_name(&target.name),
        kind: target.kind.map_or(lsp::SymbolKind::NULL, symbol_kind),
        tags: None,
        container_name: target.container_name.as_ref().map(ToString::to_string),
        location: lsp::OneOf::Left(target_location(db, target)?),
        data: None,
    })
}

pub(crate) fn call_hierarchy_item(
    db: &RoverDb,
    target: &NavigationTarget,
) -> anyhow::Result<lsp::CallHierarchyItem> {
    let link = location_link(db, None, target)?;
    Ok(lsp::CallHierarchyItem {
        name: symbol_name(&target.name),
        kind: target.kind.map_or(lsp::SymbolKind::FUNCTION, symbol_kind),
        tags: None,
        detail: target.description.clone(),
        uri: link.target_uri,
        range: link.target_range,
        selection_range: link.target_selection_range,
        data: None,
    })
}

pub(crate) fn document_highlight(
    line_index: &LineIndex,
    usage: &UsageInfo,
) -> lsp::DocumentHighlight {
    let kind = match usage.access {
        Some(ReadWriteAccess::Write | ReadWriteAccess::ReadWrite) => {
            lsp::DocumentHighlightKind::WRITE
        }
        Some(ReadWriteAccess::Read) => lsp::DocumentHighlightKind::READ,
        None => lsp::DocumentHighlightKind::TEXT,
    };
    lsp::DocumentHighlight {
        range: range(line_index, usage.range),
        kind: Some(kind),
    }
}

// Presentation

pub(crate) fn folding_range(
    line_index: &LineIndex,
    descriptor: &FoldingDescriptor,
    line_folding_only: bool,
) -> lsp::FoldingRange {
    let lsp::Range { start, end } = range(line_index, descriptor.range);
    let collapsed_text =
        (!descriptor.placeholder_text.is_empty()).then(|| descriptor.placeholder_text.clone());
    if line_folding_only {
        let end_line = if end.character == 0 && end.line > start.line {
            end.line - 1
        } else {
            end.line
        };
        lsp::FoldingRange {
            start_line: start.line,
            start_character: None,
            end_line,
            end_character: None,
            kind: None,
            collapsed_text,
        }
    } else {
        lsp::FoldingRange {
            start_line: start.line,
            start_character: Some(start.character),
            end_line: end.line,
            end_character: Some(end.character),
            kind: None,
            collapsed_text,
        }
    }
}

/// A selection range from `ranges`, ordered from the innermost.
pub(crate) fn selection_range(
    line_index: &LineIndex,
    ranges: &[TextRange],
) -> Option<lsp::SelectionRange> {
    ranges.iter().rev().fold(None, |parent, &text_range| {
        Some(lsp::SelectionRange {
            range: range(line_index, text_range),
            parent: parent.map(Box::new),
        })
    })
}

fn inlay_hint_parts(
    db: &RoverDb,
    presentation: &InlayHintPresentation,
    tooltip: Option<&str>,
    location: Option<&lsp::Location>,
    parts: &mut Vec<(String, Option<String>, Option<lsp::Location>)>,
) -> anyhow::Result<()> {
    match presentation {
        InlayHintPresentation::Text(text) => {
            if text.is_empty() {
                return Ok(());
            }
            let tooltip = tooltip.map(str::to_owned);
            let location = location.cloned();
            match parts.last_mut() {
                Some((value, last_tooltip, last_location))
                    if *last_tooltip == tooltip && *last_location == location =>
                {
                    value.push_str(text)
                }
                _ => parts.push((text.clone(), tooltip, location)),
            }
        }
        InlayHintPresentation::Sequence(children) => {
            for child in children {
                inlay_hint_parts(db, child, tooltip, location, parts)?;
            }
        }
        InlayHintPresentation::Collapsible {
            collapsed,
            expanded,
            starts_collapsed,
        } => {
            let shown = if *starts_collapsed {
                collapsed
            } else {
                expanded
            };
            inlay_hint_parts(db, shown, tooltip, location, parts)?;
        }
        InlayHintPresentation::Navigable { target, inner } => {
            let target_location = target_location(db, target)?;
            inlay_hint_parts(db, inner, tooltip, Some(&target_location), parts)?;
        }
        InlayHintPresentation::WithTooltip {
            tooltip: own_tooltip,
            inner,
        } => inlay_hint_parts(db, inner, Some(own_tooltip), location, parts)?,
    }
    Ok(())
}

pub(crate) fn inlay_hint(
    db: &RoverDb,
    line_index: &LineIndex,
    hint: &InlayHint,
) -> anyhow::Result<lsp::InlayHint> {
    let mut parts = Vec::new();
    inlay_hint_parts(db, &hint.presentation, None, None, &mut parts)?;
    // The padding of an IntelliJ hint is a few pixels of inset, a whole space in LSP clients: a
    // hint like `: i32` attaches to the binding before it, as in `let x: i32`.
    let attaches_to_preceding_text = parts
        .first()
        .is_some_and(|(value, _, _)| value.starts_with(':'));
    let label = if parts
        .iter()
        .all(|(_, tooltip, location)| tooltip.is_none() && location.is_none())
    {
        lsp::InlayHintLabel::String(parts.into_iter().map(|(value, _, _)| value).collect())
    } else {
        lsp::InlayHintLabel::LabelParts(
            parts
                .into_iter()
                .map(|(value, tooltip, location)| lsp::InlayHintLabelPart {
                    value,
                    tooltip: tooltip.map(lsp::InlayHintLabelPartTooltip::String),
                    location,
                    command: None,
                })
                .collect(),
        )
    };
    let kind = match hint.kind {
        InlayHintKind::Type | InlayHintKind::Chaining => Some(lsp::InlayHintKind::TYPE),
        InlayHintKind::Parameter => Some(lsp::InlayHintKind::PARAMETER),
        InlayHintKind::Other => None,
    };
    Ok(lsp::InlayHint {
        position: position(line_index, hint.offset),
        label,
        kind,
        text_edits: None,
        tooltip: None,
        padding_left: Some(hint.padding_left && !attaches_to_preceding_text),
        padding_right: Some(hint.padding_right),
        data: None,
    })
}

/// The command Zed shows as a list of locations.
pub(crate) const SHOW_REFERENCES_COMMAND: &str = "rust-analyzer.showReferences";

pub(crate) fn code_lens(
    db: &RoverDb,
    line_index: &LineIndex,
    uri: &lsp::Url,
    entry: &CodeVisionEntry,
) -> anyhow::Result<lsp::CodeLens> {
    let lens_range = range(line_index, entry.range);
    let command = if entry.targets.is_empty() {
        lsp::Command::new(entry.text.clone(), String::new(), None)
    } else {
        let locations = entry
            .targets
            .iter()
            .map(|target| target_location(db, target))
            .collect::<anyhow::Result<Vec<_>>>()?;
        lsp::Command::new(
            entry.text.clone(),
            SHOW_REFERENCES_COMMAND.to_owned(),
            Some(vec![
                serde_json::to_value(uri)?,
                serde_json::to_value(lens_range.start)?,
                serde_json::to_value(locations)?,
            ]),
        )
    };
    Ok(lsp::CodeLens {
        range: lens_range,
        command: Some(command),
        data: None,
    })
}

pub(crate) fn signature_help(info: &ParameterInfo) -> lsp::SignatureHelp {
    let signatures = info
        .items
        .iter()
        .map(|item| {
            let highlighted = item.highlight_range.and_then(|range| {
                let start = item.text.get(..usize::from(range.start()))?;
                let end = item.text.get(..usize::from(range.end()))?;
                Some([utf16_len(start), utf16_len(end)])
            });
            lsp::SignatureInformation {
                label: item.text.clone(),
                documentation: None,
                parameters: highlighted.map(|offsets| {
                    vec![lsp::ParameterInformation {
                        label: lsp::ParameterLabel::LabelOffsets(offsets),
                        documentation: None,
                    }]
                }),
                active_parameter: highlighted.map(|_| 0),
            }
        })
        .collect();
    let active_signature = info
        .items
        .iter()
        .position(|item| !item.disabled)
        .map(|index| index as u32);
    lsp::SignatureHelp {
        signatures,
        active_signature,
        active_parameter: info.current_parameter.map(|index| index as u32),
    }
}

// Edits

pub(crate) fn text_edits(line_index: &LineIndex, edit: &TextEdit) -> Vec<lsp::TextEdit> {
    edit.iter()
        .map(|indel| lsp::TextEdit::new(range(line_index, indel.delete), indel.insert.clone()))
        .collect()
}

fn text_document_edit(uri: lsp::Url, edits: Vec<lsp::TextEdit>) -> lsp::DocumentChangeOperation {
    lsp::DocumentChangeOperation::Edit(lsp::TextDocumentEdit {
        text_document: lsp::OptionalVersionedTextDocumentIdentifier { uri, version: None },
        edits: edits.into_iter().map(lsp::OneOf::Left).collect(),
    })
}

/// The LSP edit performing `edit`: the text edits first, then the file system operations.
pub(crate) fn workspace_edit(
    db: &RoverDb,
    edit: &WorkspaceEdit,
) -> anyhow::Result<lsp::WorkspaceEdit> {
    let mut operations = Vec::new();
    for (&file_id, text_edit) in &edit.text_edits {
        if text_edit.is_empty() {
            continue;
        }
        let line_index = line_index(db, file_id)?;
        operations.push(text_document_edit(
            file_url(db, file_id)?,
            text_edits(&line_index, text_edit),
        ));
    }
    for fs_edit in &edit.file_system_edits {
        match fs_edit {
            FileSystemEdit::Create { path, text } => {
                let uri = url(path)?;
                operations.push(lsp::DocumentChangeOperation::Op(lsp::ResourceOp::Create(
                    lsp::CreateFile {
                        uri: uri.clone(),
                        options: None,
                        annotation_id: None,
                    },
                )));
                if !text.is_empty() {
                    let start = lsp::Position::new(0, 0);
                    operations.push(text_document_edit(
                        uri,
                        vec![lsp::TextEdit::new(
                            lsp::Range::new(start, start),
                            text.clone(),
                        )],
                    ));
                }
            }
            FileSystemEdit::Move { from, to } => {
                operations.push(lsp::DocumentChangeOperation::Op(lsp::ResourceOp::Rename(
                    lsp::RenameFile {
                        old_uri: url(from)?,
                        new_uri: url(to)?,
                        options: None,
                        annotation_id: None,
                    },
                )));
            }
            FileSystemEdit::Delete { path } => {
                operations.push(lsp::DocumentChangeOperation::Op(lsp::ResourceOp::Delete(
                    lsp::DeleteFile {
                        uri: url(path)?,
                        options: Some(lsp::DeleteFileOptions {
                            recursive: Some(true),
                            ignore_if_not_exists: Some(true),
                            annotation_id: None,
                        }),
                    },
                )));
            }
        }
    }
    Ok(lsp::WorkspaceEdit {
        changes: None,
        document_changes: Some(lsp::DocumentChanges::Operations(operations)),
        change_annotations: None,
    })
}

// Semantic tokens

/// The semantic token type and modifiers of a color, aligned with Zed's
/// `semantic_token_rules.json` for Rust.
pub(crate) fn semantic_token(color: RsColor) -> (&'static str, &'static [&'static str]) {
    match color {
        RsColor::Variable => ("variable", &[]),
        RsColor::MutBinding => ("variable", &["mutable"]),
        RsColor::Field => ("property", &[]),
        RsColor::Constant => ("const", &["constant"]),
        RsColor::Static => ("static", &[]),
        RsColor::MutStatic => ("static", &["mutable"]),
        RsColor::Function => ("function", &["declaration"]),
        RsColor::Method => ("method", &["declaration"]),
        RsColor::AssocFunction => ("method", &["static", "declaration"]),
        RsColor::FunctionCall => ("function", &[]),
        RsColor::MethodCall => ("method", &[]),
        RsColor::AssocFunctionCall => ("method", &["static"]),
        RsColor::Macro => ("macro", &[]),
        RsColor::Parameter => ("parameter", &[]),
        RsColor::MutParameter => ("parameter", &["mutable"]),
        RsColor::SelfParameter => ("selfKeyword", &[]),
        RsColor::Lifetime => ("lifetime", &[]),
        RsColor::TypeParameter => ("typeParameter", &[]),
        RsColor::ConstParameter => ("constParameter", &["constant"]),
        RsColor::PrimitiveType => ("builtinType", &[]),
        RsColor::Struct => ("struct", &[]),
        RsColor::Union => ("union", &[]),
        RsColor::Trait => ("interface", &[]),
        RsColor::Enum => ("enum", &[]),
        RsColor::EnumVariant => ("enumMember", &[]),
        RsColor::TypeAlias => ("typeAlias", &[]),
        RsColor::Crate => ("namespace", &["crateRoot"]),
        RsColor::Module => ("namespace", &[]),
        RsColor::Keyword => ("keyword", &[]),
        RsColor::KeywordUnsafe => ("keyword", &["unsafe"]),
        RsColor::Char | RsColor::String => ("string", &[]),
        RsColor::Number => ("number", &[]),
        RsColor::ValidStringEscape => ("escapeSequence", &[]),
        RsColor::InvalidStringEscape => ("invalidEscapeSequence", &[]),
        RsColor::FormatParameter | RsColor::FormatSpecifier => ("formatSpecifier", &[]),
        RsColor::BlockComment | RsColor::EolComment => ("comment", &[]),
        RsColor::DocComment | RsColor::DocEmphasis | RsColor::DocStrong => {
            ("comment", &["documentation"])
        }
        RsColor::DocHeading => ("comment", &["documentation", "docHeading"]),
        RsColor::DocLink => ("comment", &["documentation", "docLink"]),
        RsColor::DocCode => ("comment", &["documentation", "docCode"]),
        RsColor::Braces => ("brace", &[]),
        RsColor::Brackets => ("bracket", &[]),
        RsColor::Parentheses => ("parenthesis", &[]),
        RsColor::Operators => ("operator", &[]),
        RsColor::QOperator => ("operator", &["controlFlow"]),
        RsColor::Semicolon => ("semicolon", &[]),
        RsColor::Dot => ("dot", &[]),
        RsColor::Comma => ("comma", &[]),
        RsColor::Attribute => ("attribute", &[]),
        RsColor::UnsafeCode => ("unsafeCode", &["unsafe"]),
        RsColor::CfgDisabledCode => ("cfgDisabled", &["inactive"]),
        RsColor::GeneratedItem => ("generatedItem", &["macro"]),
    }
}

/// The token types of the legend, in order: the ones of Zed's `semantic_token_rules.json` for
/// Rust and the additive ones of Rover.
pub(crate) const TOKEN_TYPES: &[&str] = &[
    "variable",
    "parameter",
    "selfKeyword",
    "property",
    "const",
    "constParameter",
    "static",
    "function",
    "method",
    "macro",
    "procMacro",
    "lifetime",
    "typeParameter",
    "builtinType",
    "struct",
    "union",
    "enum",
    "interface",
    "typeAlias",
    "enumMember",
    "namespace",
    "keyword",
    "attribute",
    "builtinAttribute",
    "escapeSequence",
    "invalidEscapeSequence",
    "formatSpecifier",
    "comment",
    "string",
    "number",
    "brace",
    "bracket",
    "parenthesis",
    "operator",
    "semicolon",
    "dot",
    "comma",
    "unsafeCode",
    "cfgDisabled",
    "generatedItem",
];

/// The token modifiers of the legend, in order.
pub(crate) const TOKEN_MODIFIERS: &[&str] = &[
    "mutable",
    "constant",
    "declaration",
    "static",
    "crateRoot",
    "unsafe",
    "documentation",
    "docHeading",
    "docLink",
    "docCode",
    "controlFlow",
    "inactive",
    "macro",
];

struct Legend {
    legend: lsp::SemanticTokensLegend,
    /// The token type index and modifier bitset of every color.
    encoding: FxHashMap<RsColor, (u32, u32)>,
}

static LEGEND: LazyLock<Legend> = LazyLock::new(|| {
    let index_of = |names: &[&str], name: &str| {
        names
            .iter()
            .position(|it| *it == name)
            .unwrap_or_else(|| panic!("`{name}` is missing from the semantic token legend"))
    };
    let encoding = RsColor::ALL
        .into_iter()
        .map(|color| {
            let (token_type, token_modifiers) = semantic_token(color);
            let bitset = token_modifiers.iter().fold(0u32, |bitset, modifier| {
                bitset | 1 << index_of(TOKEN_MODIFIERS, modifier)
            });
            (color, (index_of(TOKEN_TYPES, token_type) as u32, bitset))
        })
        .collect();
    Legend {
        legend: lsp::SemanticTokensLegend {
            token_types: TOKEN_TYPES
                .iter()
                .map(|it| lsp::SemanticTokenType::new(it))
                .collect(),
            token_modifiers: TOKEN_MODIFIERS
                .iter()
                .map(|it| lsp::SemanticTokenModifier::new(it))
                .collect(),
        },
        encoding,
    }
});

pub(crate) fn semantic_tokens_legend() -> lsp::SemanticTokensLegend {
    LEGEND.legend.clone()
}

/// Resolves overlapping highlights into disjoint ones: a highlight nested in another one wins
/// over it, and a highlight crossing the end of an enclosing one is cut there.
fn flatten_highlights(mut highlights: Vec<HighlightRange>) -> Vec<HighlightRange> {
    highlights.retain(|highlight| !highlight.range.is_empty());
    highlights.sort_by_key(|highlight| {
        (
            highlight.range.start(),
            std::cmp::Reverse(highlight.range.end()),
        )
    });

    let mut flat = Vec::with_capacity(highlights.len());
    let mut stack: Vec<HighlightRange> = Vec::new();
    let mut cursor = TextSize::new(0);
    fn emit(flat: &mut Vec<HighlightRange>, cursor: &mut TextSize, end: TextSize, color: RsColor) {
        if *cursor < end {
            flat.push(HighlightRange {
                range: TextRange::new(*cursor, end),
                color,
            });
            *cursor = end;
        }
    }
    for mut highlight in highlights {
        while let Some(top) = stack.last().copied() {
            if top.range.end() > highlight.range.start() {
                break;
            }
            emit(&mut flat, &mut cursor, top.range.end(), top.color);
            stack.pop();
        }
        if let Some(top) = stack.last().copied() {
            emit(&mut flat, &mut cursor, highlight.range.start(), top.color);
            if highlight.range.end() > top.range.end() {
                highlight.range = TextRange::new(highlight.range.start(), top.range.end());
            }
        }
        cursor = cursor.max(highlight.range.start());
        stack.push(highlight);
    }
    while let Some(top) = stack.pop() {
        emit(&mut flat, &mut cursor, top.range.end(), top.color);
    }
    flat
}

/// The edit turning the semantic tokens `old` into `new`: the tokens between their common
/// prefix and suffix are replaced. Empty if they are equal.
pub(crate) fn semantic_token_edits(
    old: &[lsp::SemanticToken],
    new: &[lsp::SemanticToken],
) -> Vec<lsp::SemanticTokensEdit> {
    let prefix = old
        .iter()
        .zip(new)
        .take_while(|(old, new)| old == new)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let deleted = &old[prefix..old.len() - suffix];
    let inserted = &new[prefix..new.len() - suffix];
    if deleted.is_empty() && inserted.is_empty() {
        return Vec::new();
    }
    // Edits count the integers of the encoded tokens, five per token
    vec![lsp::SemanticTokensEdit {
        start: 5 * prefix as u32,
        delete_count: 5 * deleted.len() as u32,
        data: Some(inserted.to_vec()),
    }]
}

/// Encodes highlights as LSP semantic tokens, splitting multi-line highlights into one token
/// per line.
pub(crate) fn semantic_tokens(
    line_index: &LineIndex,
    highlights: Vec<HighlightRange>,
) -> lsp::SemanticTokens {
    let mut data = Vec::new();
    let mut previous = lsp::Position::new(0, 0);
    let mut push = |start: lsp::Position, length: u32, (token_type, modifiers): (u32, u32)| {
        if length == 0 {
            return;
        }
        let delta_line = start.line - previous.line;
        let delta_start = if delta_line == 0 {
            start.character - previous.character
        } else {
            start.character
        };
        data.push(lsp::SemanticToken {
            delta_line,
            delta_start,
            length,
            token_type,
            token_modifiers_bitset: modifiers,
        });
        previous = start;
    };
    for highlight in flatten_highlights(highlights) {
        let encoding = LEGEND.encoding[&highlight.color];
        let start = position(line_index, highlight.range.start());
        let end = position(line_index, highlight.range.end());
        if start.line == end.line {
            push(start, end.character - start.character, encoding);
            continue;
        }
        for line in start.line..=end.line {
            let line_start = if line == start.line {
                start.character
            } else {
                0
            };
            let line_end = if line == end.line {
                end.character
            } else {
                line_index
                    .line_range(line)
                    .map(|range| position(line_index, range.end() - TextSize::of("\n")).character)
                    .unwrap_or(line_start)
            };
            push(
                lsp::Position::new(line, line_start),
                line_end.saturating_sub(line_start),
                encoding,
            );
        }
    }
    lsp::SemanticTokens {
        result_id: None,
        data,
    }
}
