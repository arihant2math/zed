//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceConstant/RsIntroduceConstantHandler.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsConstantExt, RsElementExt, RsReferenceElement,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsConstant, RsExpr, RsPath};
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::fixes::add_remaining_arms_fix::inserted_ranges;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::{Editor, InlineTemplate, TemplateExpression, TemplateSegment};
use crate::framework::editor_ext::EditorExt;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::introduce_constant::ui::{InsertionCandidate, show_insertion_chooser};
use crate::refactoring::{
    RsNameSuggestionsRsExprExt, find_candidate_expressions_to_extract, find_occurrences,
    freshen_name, show_expression_chooser, show_occurrences_chooser,
};
use crate::utils::import::import_utils::ImportUtilsImportCandidateExt;

const PRIMARY_VARIABLE_NAME: &str = "PrimaryVariable";
const OTHER_VARIABLE_NAME: &str = "OtherVariable";

#[derive(Debug, Clone, Copy, Default)]
pub struct RsIntroduceConstantHandler;

impl RsIntroduceConstantHandler {
    fn handle_expressions(ctx: &mut RefactoringContext<'_>, exprs: Vec<PsiNode<RsExpr>>) {
        match exprs.as_slice() {
            [] => {
                let message = if ctx.editor.has_selection() {
                    "Selected block should represent an expression"
                } else {
                    "Cannot perform refactoring using selected element(s)"
                };
                ctx.editor.show_error_hint(message);
            }
            [expr] => extract_expression(ctx, expr),
            _ => {
                let chosen = show_expression_chooser(ctx.db, &*ctx.editor, &mut *ctx.ui, &exprs);
                if let Some(expr) = chosen {
                    extract_expression(ctx, &expr);
                }
            }
        }
    }
}

impl RefactoringHandler for RsIntroduceConstantHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        file.as_file().is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let db = ctx.db;
        let Some(file) = ctx.file.as_file() else {
            return;
        };
        let exprs = find_candidate_expressions_to_extract(db, &*ctx.editor, file)
            .into_iter()
            .filter(|expr| is_extractable(db, expr))
            .collect();
        RsIntroduceConstantHandler::handle_expressions(ctx, exprs);
    }
}

fn is_extractable(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    match expr.syntax_node(db) {
        RsExpr::LitExpr(_) => true,
        RsExpr::BinaryExpr(binary) => {
            binary
                .left()
                .is_some_and(|left| is_extractable(db, &PsiNode::new(left)))
                && binary
                    .right()
                    .is_none_or(|right| is_extractable(db, &PsiNode::new(right)))
        }
        RsExpr::PathExpr(path_expr) => path_expr
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db)?.resolve(db))
            .and_then(|target| target.cast::<PsiNode<RsConstant>>())
            .is_some_and(|constant| constant.is_const(db)),
        _ => false,
    }
}

fn find_existing_bindings(
    db: &RoverDb,
    candidate: &InsertionCandidate,
    occurrences: &[PsiNode<RsExpr>],
) -> FxHashSet<SmolStr> {
    let mut bindings: FxHashSet<SmolStr> = candidate
        .parent
        .syntax(db)
        .children()
        .next()
        .map(|first| {
            PsiNode::<RsNode>::new(RsNode::cast(first).expect("invariant: any node is an `RsNode`"))
        })
        .map(|first| first.get_all_visible_bindings(db))
        .unwrap_or_default()
        .into_iter()
        .map(SmolStr::from)
        .collect();
    for occurrence in occurrences {
        bindings.extend(
            occurrence
                .get_local_variable_visible_bindings(db)
                .into_keys()
                .map(SmolStr::from),
        );
    }
    bindings
}

fn replace_with_constant(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
    occurrences: &[PsiNode<RsExpr>],
    candidate: &InsertionCandidate,
    existing_bindings: &FxHashSet<SmolStr>,
) {
    let db = ctx.db;
    let suggested_names = expr.suggested_names(db);

    let name = suggested_names
        .all
        .iter()
        .map(|name| name.to_uppercase())
        .find(|name| !existing_bindings.contains(name.as_str()))
        .unwrap_or_else(|| {
            let used_names = existing_bindings
                .iter()
                .map(|name| name.to_string())
                .collect();
            freshen_name(&suggested_names.default.to_uppercase(), &used_names)
        });

    let Some(file_id) = expr.file_id().filter(|&it| it == ctx.editor.file_id()) else {
        tracing::error!("cannot introduce a constant: the expression is not in the edited file");
        return;
    };
    let Some(text) = db.file_text(file_id) else {
        return;
    };
    let ty = expr.type_(db).render_insertion_safe(
        db,
        None,
        usize::MAX,
        &FxHashSet::default(),
        true,
        true,
        true,
        true,
    );
    let constant_text = format!("const {name}: {ty} = {};", expr.text(db));

    let anchor_start = candidate.anchor.text_range().start();
    let line_start = text[..usize::from(anchor_start)]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    let indent = Some(&text[line_start..usize::from(anchor_start)])
        .filter(|prefix| prefix.chars().all(char::is_whitespace))
        .unwrap_or_default();
    let insertion = format!("{constant_text}\n{indent}");

    let mut ranges: Vec<TextRange> = occurrences.iter().map(|it| it.text_range()).collect();
    ranges.sort_by_key(|range| range.start());
    let mut builder = TextEdit::builder();
    builder.insert(anchor_start, insertion.clone());
    for range in &ranges {
        builder.replace(*range, name.clone());
    }
    let edit = match builder.finish() {
        Ok(edit) => edit,
        Err(error) => {
            tracing::error!("cannot introduce a constant: {error}");
            return;
        }
    };

    let insertion_len = TextSize::of(insertion.as_str());
    let (Some(constant_start), Some(usages)) = (
        edit.apply_to_offset(anchor_start),
        ranges
            .iter()
            .map(|range| token_start_after(&edit, range.start()))
            .collect::<Option<Vec<_>>>(),
    ) else {
        return;
    };
    let name_offset = constant_start + TextSize::of("const ");

    if let Err(error) = ctx.transaction.add_file_edit(file_id, edit) {
        tracing::error!("cannot introduce a constant: {error}");
        return;
    }
    if let Err(error) = ctx.commit() {
        tracing::error!("cannot introduce a constant: {error}");
        return;
    }
    let Some((mut name_offset, mut usages)) = reformat(
        ctx,
        file_id,
        &[TextRange::at(constant_start, insertion_len)],
        name_offset,
        usages,
    ) else {
        return;
    };

    for index in 0..usages.len() {
        let Some(path) = path_at(db, file_id, usages[index]) else {
            continue;
        };
        if path.reference(db).and_then(|it| it.resolve(db)).is_some() {
            continue;
        }
        let Some(constant) = constant_at(db, file_id, name_offset) else {
            break;
        };
        let Some(target) = AnyRsQualifiedNamedElement::from_psi_node(constant.psi()) else {
            continue;
        };
        let mut candidates = Vec::new();
        RsImportHelper::import_element(db, &path, target, &mut |candidate| {
            candidates.push(candidate.clone())
        });
        if candidates.is_empty() {
            continue;
        }
        let Some(root) = db.rust_syntax(file_id) else {
            break;
        };
        let mut editor = SyntaxEditor::new(root);
        for candidate in &candidates {
            candidate.import(db, &mut editor, &path);
        }
        let import_edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot import the introduced constant: {error}");
                continue;
            }
        };
        let (Some(new_name_offset), Some(new_usages)) = (
            token_start_after(&import_edit, name_offset),
            usages
                .iter()
                .map(|offset| token_start_after(&import_edit, *offset))
                .collect::<Option<Vec<_>>>(),
        ) else {
            break;
        };
        let inserted = inserted_ranges(&import_edit);
        if let Err(error) = ctx.transaction.add_file_edit(file_id, import_edit) {
            tracing::error!("cannot import the introduced constant: {error}");
            break;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot import the introduced constant: {error}");
            break;
        }
        let Some((new_name_offset, new_usages)) =
            reformat(ctx, file_id, &inserted, new_name_offset, new_usages)
        else {
            break;
        };
        name_offset = new_name_offset;
        usages = new_usages;
    }

    ctx.editor.move_caret_to_offset(name_offset);
    let name_range = TextRange::at(name_offset, TextSize::of(name.as_str()));
    let mut segments = vec![TemplateSegment {
        range: name_range,
        variable: SmolStr::new_static(PRIMARY_VARIABLE_NAME),
        expression: TemplateExpression::Original,
        always_stop_at: true,
    }];
    segments.extend(usages.into_iter().map(|offset| TemplateSegment {
        range: TextRange::at(offset, TextSize::of(name.as_str())),
        variable: SmolStr::new_static(OTHER_VARIABLE_NAME),
        expression: TemplateExpression::Variable(SmolStr::new_static(PRIMARY_VARIABLE_NAME)),
        always_stop_at: false,
    }));
    let template = InlineTemplate {
        range: name_range,
        segments,
    };
    if let Err(error) = ctx.editor.run_template(template, Vec::new()) {
        tracing::error!("cannot rename the introduced constant: {error}");
    }
}

/// Reformats `ranges` of the current text of `file_id` and maps the token starts `name_offset`
/// and `usages` to the reformatted text.
fn reformat(
    ctx: &mut RefactoringContext<'_>,
    file_id: FileId,
    ranges: &[TextRange],
    name_offset: TextSize,
    usages: Vec<TextSize>,
) -> Option<(TextSize, Vec<TextSize>)> {
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Some((name_offset, usages));
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &text, ranges, settings.common_settings());
    if edit.is_empty() {
        return Some((name_offset, usages));
    }
    let name_offset = token_start_after(&edit, name_offset)?;
    let usages = usages
        .into_iter()
        .map(|offset| token_start_after(&edit, offset))
        .collect::<Option<Vec<_>>>()?;
    if let Err(error) = ctx.transaction.add_file_edit(file_id, edit) {
        tracing::error!("cannot reformat the introduced constant: {error}");
        return None;
    }
    if let Err(error) = ctx.commit() {
        tracing::error!("cannot reformat the introduced constant: {error}");
        return None;
    }
    Some((name_offset, usages))
}

/// Maps the start of a token at `offset` to the text edited by `edit`, which may insert text
/// right before the token.
fn token_start_after(edit: &TextEdit, offset: TextSize) -> Option<TextSize> {
    let start = edit.apply_to_offset(offset)?;
    let inserted_before: TextSize = edit
        .iter()
        .filter(|indel| indel.delete.is_empty() && indel.delete.start() == offset)
        .map(|indel| TextSize::of(indel.insert.as_str()))
        .sum();
    Some(start + inserted_before)
}

fn path_at(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<PsiNode<RsPath>> {
    let root = db.rust_syntax(file_id)?;
    let path = root
        .token_at_offset(offset)
        .right_biased()?
        .parent_ancestors()
        .find(|node| RsPath::can_cast(node.kind()) && node.text_range().start() == offset)?;
    PsiNode::from_file_ptr(db, file_id, SyntaxNodePtr::new(&path))
}

fn constant_at(
    db: &RoverDb,
    file_id: FileId,
    name_offset: TextSize,
) -> Option<PsiNode<RsConstant>> {
    let root = db.rust_syntax(file_id)?;
    let constant = root
        .token_at_offset(name_offset)
        .right_biased()?
        .parent_ancestors()
        .find_map(RsConstant::cast)?;
    PsiNode::from_file_ptr(db, file_id, SyntaxNodePtr::new(constant.syntax()))
}

fn extract_expression(ctx: &mut RefactoringContext<'_>, expr: &PsiNode<RsExpr>) {
    let occurrences = find_occurrences(ctx.db, expr);
    let Some(occurrences_to_replace) =
        show_occurrences_chooser(ctx.db, &*ctx.editor, &mut *ctx.ui, expr, &occurrences)
    else {
        return;
    };
    let Some(candidate) = show_insertion_chooser(ctx, expr) else {
        return;
    };
    let bindings = find_existing_bindings(ctx.db, &candidate, &occurrences);
    replace_with_constant(ctx, expr, &occurrences_to_replace, &candidate, &bindings);
}
