//! The problems and highlights of a file: syntax errors, annotators, inspections, and the
//! annotations of macro expansions mapped back to the macro calls.

use std::sync::Arc;

use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_ide::annotator::{ALL_ANNOTATORS, RsMacroExpansionHighlightingPass};
use rover_ide::framework::{
    Annotation, AnnotationHolder, AnnotationSession, HighlightSeverity, LocalInspection,
    ProblemsHolder, annotate_tree_without_macro_expansions, annotator_colors, inspect_tree,
};
use rover_ide::inspections::ALL_INSPECTIONS;
use rover_ide::inspections::rs_local_inspection_tool::RsMacroExpansionMapper;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;

use crate::engine::analysis::{is_rust_file, rust_root};
use crate::engine::guarded;
use crate::engine::hover::html_to_text;

/// Which passes run over a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passes {
    pub annotators: bool,
    pub inspections: bool,
}

impl Passes {
    pub const ALL: Passes = Passes {
        annotators: true,
        inspections: true,
    };
    pub const HIGHLIGHTING: Passes = Passes {
        annotators: true,
        inspections: false,
    };
}

/// The annotations of a file, problems and highlights, restricted to `range` if given.
pub fn annotations(
    db: &RoverDb,
    file_id: FileId,
    passes: Passes,
    range: Option<TextRange>,
) -> Vec<Annotation> {
    let mut annotations = if is_rust_file(db, file_id) {
        rust_annotations(db, file_id, passes)
    } else if is_cargo_toml(db, file_id) {
        toml_annotations(db, file_id, passes)
    } else {
        Vec::new()
    };
    if let Some(range) = range {
        annotations.retain(|annotation| annotation.range.intersect(range).is_some());
    }
    for annotation in &mut annotations {
        normalize_message(annotation);
    }
    annotations
}

/// The colors the annotators give to a Rust file, recomputed only for the items changed since
/// the previous request (see [`annotator_colors`]), and the colors of the macro calls of the
/// file highlighted by their expansions.
pub fn highlighting_colors(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
) -> Vec<(TextRange, RsColor)> {
    let mut colors = annotator_colors(db, file_id, root, ALL_ANNOTATORS);
    let expansions = guarded("RsMacroExpansionHighlightingPass", || {
        let mut pass = RsMacroExpansionHighlightingPass::new(file_id, root.text_range());
        pass.do_collect_information(db);
        pass.into_results()
    });
    colors.extend(
        expansions
            .into_iter()
            .flatten()
            .filter_map(|annotation| Some((annotation.range, annotation.text_attributes?))),
    );
    colors
}

/// Turns HTML messages into plain text and moves a trailing `[E0123]` error code into the
/// error code of the annotation.
fn normalize_message(annotation: &mut Annotation) {
    let Some(message) = &annotation.message else {
        return;
    };
    let mut text = if message.starts_with("<html>") {
        html_to_text(message)
    } else {
        message.clone()
    };
    if let Some(start) = text.find(" [E")
        && let Some(length) = text[start + 2..].find(']')
    {
        let code = &text[start + 2..start + 2 + length];
        if code.len() == 5 && code[1..].bytes().all(|it| it.is_ascii_digit()) {
            if annotation.error_code.is_none() {
                annotation.error_code = Some(code.into());
            }
            text.replace_range(start..start + 3 + length, "");
        }
    }
    annotation.message = Some(text);
}

fn is_cargo_toml(db: &RoverDb, file_id: FileId) -> bool {
    db.file_path(file_id)
        .is_some_and(|path| path.name() == "Cargo.toml")
}

fn rust_annotations(db: &RoverDb, file_id: FileId, passes: Passes) -> Vec<Annotation> {
    let Some(root) = rust_root(db, file_id) else {
        return Vec::new();
    };
    // One mapper for all passes, so that whether the file is enabled by cfg is computed once
    let mapper = Arc::new(RsMacroExpansionMapper::new(file_id));
    let session = || AnnotationSession::new(file_id).with_expansion_mapper(mapper.clone());
    let mut annotations = Vec::new();
    if passes.annotators {
        if let Some(parse) = db.parse_rust_file(file_id) {
            annotations.extend(parse.syntax_errors().iter().map(|error| {
                Annotation::new(
                    error.range,
                    HighlightSeverity::Error,
                    Some(error.message.clone()),
                )
            }));
        }
        for (name, annotator) in ALL_ANNOTATORS {
            let found = guarded(name, || {
                let mut holder = AnnotationHolder::new(session());
                annotate_tree_without_macro_expansions(db, &root, &[*annotator], &mut holder);
                holder.into_annotations()
            });
            annotations.extend(found.into_iter().flatten());
        }
        let expansions = guarded("RsMacroExpansionHighlightingPass", || {
            let mut pass = RsMacroExpansionHighlightingPass::new(file_id, root.text_range());
            pass.do_collect_information(db);
            pass.into_results()
        });
        annotations.extend(expansions.into_iter().flatten());
    }
    if passes.inspections {
        for inspection in ALL_INSPECTIONS {
            annotations.extend(inspect(db, &root, *inspection, session));
        }
    }
    annotations
}

fn toml_annotations(db: &RoverDb, file_id: FileId, passes: Passes) -> Vec<Annotation> {
    let Some(file) = db.parse_toml_file(file_id) else {
        return Vec::new();
    };
    let mut annotations: Vec<Annotation> = file
        .syntax_errors()
        .into_iter()
        .map(|error| {
            Annotation::new(
                error.range,
                HighlightSeverity::Error,
                Some(error.message.to_string()),
            )
        })
        .collect();
    if passes.inspections {
        let root = file.syntax().clone();
        for inspection in rover_toml::inspections::ALL_INSPECTIONS {
            annotations.extend(inspect(db, &root, *inspection, || {
                AnnotationSession::new(file_id)
            }));
        }
    }
    annotations
}

/// The problems `inspection` reports in a file, as annotations.
fn inspect(
    db: &RoverDb,
    root: &SyntaxNode,
    inspection: &dyn LocalInspection,
    session: impl Fn() -> AnnotationSession,
) -> Vec<Annotation> {
    if !inspection.is_enabled_by_default() {
        return Vec::new();
    }
    let problems = guarded(inspection.short_name(), || {
        let mut holder = ProblemsHolder::new(session());
        inspect_tree(db, root, inspection, &mut holder);
        holder.into_problems()
    });
    let default_severity = inspection.default_severity();
    problems
        .into_iter()
        .flatten()
        .map(|problem| {
            let mut annotation = Annotation::new(
                problem.range,
                problem.highlight_type.severity(default_severity),
                Some(problem.description),
            );
            annotation.highlight_kind = Some(problem.highlight_type);
            annotation.after_end_of_line = problem.after_end_of_line;
            annotation.fixes = problem.fixes;
            annotation
        })
        .collect()
}
