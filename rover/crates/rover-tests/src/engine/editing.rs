//! Editing: formatting, surround-with and refactorings, driven the way the IntelliJ actions
//! drive the Rust extensions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::notifications::RecordingNotificationSink;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsMod;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_db::GlobalSearchScope;
use rover_db::edit::text_diff;
use rover_db::{Change, RoverDb};
use rover_ide::actions::mover::ALL_STATEMENT_UP_DOWN_MOVERS;
use rover_ide::actions::mover::rs_line_mover::{LineRange, MoveInfo};
use rover_ide::actions::rustfmt_cargo_project_action::RustfmtCargoProjectAction;
use rover_ide::actions::rustfmt_file_action::RustfmtFileAction;
use rover_ide::formatter::CodeStyleSettings;
use rover_ide::formatter::code_style_manager::{adjust_line_indent, reformat_editor};
use rover_ide::formatter::rustfmt_formatting_service::{
    AsyncDocumentFormattingService, AsyncFormattingRequest, FormattingReason,
    RustfmtFormattingService,
};
use rover_ide::formatter::settings::RsCodeStyleSettings;
use rover_ide::framework::{
    ActionContext, ChangeSignatureInput, ChangeSignatureParameter, CommonCodeStyleSettings, Editor,
    ExpressionChooserInput, ExpressionChooserStep, ExtractFunctionInput, ExtractFunctionParameter,
    ExtractStructFieldsInput, FunctionVisibility, MemberChooserInput, MockRefactoringUi,
    MoveFilesInput, RefactoringContext, RefactoringHandler, RefactoringPrepareData,
    RefactoringUserInput, SurroundDescriptor, Surrounder, find_element_at,
};
use rover_ide::refactoring::convert_struct::{
    RsConvertToNamedFieldsAction, RsConvertToTupleAction,
};
use rover_ide::refactoring::extract_enum_variant::RsExtractEnumVariantAction;
use rover_ide::refactoring::extract_function::RsExtractFunctionHandler;
use rover_ide::refactoring::extract_struct_fields::RsExtractStructFieldsAction;
use rover_ide::refactoring::extract_trait::RsExtractTraitHandler;
use rover_ide::refactoring::generate::constructor::GenerateConstructorAction;
use rover_ide::refactoring::generate::getter::GenerateGetterAction;
use rover_ide::refactoring::generate::setter::GenerateSetterAction;
use rover_ide::refactoring::implement_members::ImplementMembersHandler;
use rover_ide::refactoring::inline_function::RsInlineFunctionHandler;
use rover_ide::refactoring::inline_type_alias::RsInlineTypeAliasHandler;
use rover_ide::refactoring::inline_value::{
    InlineValueMode, RsInlineValueHandler, with_mock_inline_value_mode,
};
use rover_ide::refactoring::introduce_constant::RsIntroduceConstantHandler;
use rover_ide::refactoring::introduce_parameter::RsIntroduceParameterHandler;
use rover_ide::refactoring::introduce_variable::RsIntroduceVariableHandler;
use rover_ide::refactoring::move_::{
    FileOrDirectory, MOVE_TARGET_FILE_PATH_KEY, MOVE_TARGET_MOD_KEY,
    RsMoveFilesOrDirectoriesHandler, RsMoveTopLevelItemsHandler,
};
use rover_ide::refactoring::rs_directory_rename_processor::RsDirectoryRenameProcessor;
use rover_ide::refactoring::rs_import_optimizer::RsImportOptimizer;
use rover_ide::refactoring::{AllRenames, RenameTarget, RsRenameProcessor, UsageInfo};
use rover_ide::surround_with::expression::RsExpressionSurroundDescriptor;
use rover_ide::surround_with::statement::RsStatementsSurroundDescriptor;
use rover_ide::typing::assist::RsSmartEnterProcessor;
use rover_syntax::generated::nodes::RsTypeAlias;
use rover_syntax::text_edit::TextEditBuilder;
use rover_test_harness::hooks::{HookError, HookResult, RefactoringRequest};

use super::resolve::find_target_element;
use super::text_occurrences::usages_in_strings_and_comments;

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

fn commit_editor(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

fn rs_file_base(db: &RoverDb, editor: &Editor) -> HookResult<RsFileBase> {
    RsFileBase::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))
}

/// `CodeStyleManager.reformatText` with the code style of the project, the default one unless a
/// test registered its own [`CodeStyleSettings`].
pub fn reformat(db: &RoverDb, editor: &mut Editor, range: Option<TextRange>) -> HookResult<()> {
    if reformat_with_rustfmt(db, editor, range)? {
        return Ok(());
    }
    let settings = db.try_service::<CodeStyleSettings>().unwrap_or_else(|| {
        Arc::new(CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        ))
    });
    reformat_editor(editor, range, &settings)
        .map_err(|error| failed(format!("cannot reformat: {error}")))?;
    commit_editor(db, editor)
}

/// The request of a whole-file formatting with rustfmt, the asynchronous formatting service of
/// `CodeStyleManager.reformatText`, completed on the calling thread.
struct RustfmtRequest {
    text: String,
    file: FileId,
    result: Mutex<Option<Result<Option<String>, String>>>,
}

impl AsyncFormattingRequest for RustfmtRequest {
    fn document_text(&self) -> String {
        self.text.clone()
    }

    fn file(&self) -> Option<FileId> {
        Some(self.file)
    }

    fn on_text_ready(&self, updated_text: Option<&str>) {
        *self.result.lock() = Some(Ok(updated_text.map(str::to_owned)));
    }

    fn on_error(&self, title: &str, message: &str) {
        *self.result.lock() = Some(Err(format!("{title}: {message}")));
    }
}

/// `FormattingServiceUtil.formatRange` with the `ReformatCode` reason: rustfmt formats whole
/// files only, when the project settings enable it; returns whether it was used.
fn reformat_with_rustfmt(
    db: &RoverDb,
    editor: &mut Editor,
    range: Option<TextRange>,
) -> HookResult<bool> {
    let whole_file = TextRange::up_to(TextSize::of(editor.text()));
    if range.is_some_and(|it| it != whole_file) {
        return Ok(false);
    }
    let file = editor.file_id();
    let service = RustfmtFormattingService::new(Arc::new(RecordingNotificationSink::default()));
    if !service.can_format(db, file, FormattingReason::ReformatCode) {
        return Ok(false);
    }
    commit_editor(db, editor)?;
    let request = Arc::new(RustfmtRequest {
        text: editor.text().to_owned(),
        file,
        result: Mutex::new(None),
    });
    let Some(task) = service.create_formatting_task(db, request.clone()) else {
        return Ok(false);
    };
    task.run();
    let result = request.result.lock().take();
    match result {
        Some(Ok(Some(text))) => {
            let edit = text_diff(editor.text(), &text);
            editor
                .apply_edit(&edit)
                .map_err(|error| failed(format!("cannot apply the rustfmt result: {error:?}")))?;
            commit_editor(db, editor)?;
        }
        Some(Err(message)) => return Err(failed(message)),
        Some(Ok(None)) | None => {}
    }
    Ok(true)
}

/// `Cargo.RustfmtFile`.
fn rustfmt_file(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    commit_editor(db, editor)?;
    if !RustfmtFileAction.update(db, editor) {
        return Ok(());
    }
    RustfmtFileAction.action_performed(db, editor, &RecordingNotificationSink::default());
    commit_editor(db, editor)
}

/// `Cargo.RustfmtCargoProject`: saves the documents, runs `cargo fmt` and reloads the files of
/// the project, the editor showing the new text of its file.
fn rustfmt_cargo_project(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    commit_editor(db, editor)?;
    let file = db.file_path(editor.file_id());
    if !RustfmtCargoProjectAction.update(db, file.as_ref()) {
        return Ok(());
    }
    if let Some(path) = &file {
        db.vfs()
            .write_file(path, editor.text())
            .map_err(|error| failed(format!("cannot save {path}: {error}")))?;
    }
    RustfmtCargoProjectAction.action_performed(
        db,
        file.as_ref(),
        &RecordingNotificationSink::default(),
    );
    if let Some(path) = file {
        let mut change = Change::new();
        change.reload_file(path);
        db.apply_change(change)
            .map_err(|error| failed(format!("cannot reload the file: {error}")))?;
    }
    let text = db
        .file_text(editor.file_id())
        .ok_or_else(|| failed("the file of the editor is gone"))?;
    let edit = text_diff(editor.text(), &text);
    editor
        .apply_edit(&edit)
        .map_err(|error| failed(format!("cannot update the editor: {error:?}")))?;
    commit_editor(db, editor)
}

pub fn perform_editor_action(db: &RoverDb, editor: &mut Editor, action_id: &str) -> HookResult<()> {
    match action_id {
        "MoveStatementUp" => move_statement(db, editor, false),
        "MoveStatementDown" => move_statement(db, editor, true),
        "MoveElementLeft" => super::move_element::move_element_left_right(db, editor, true),
        "MoveElementRight" => super::move_element::move_element_left_right(db, editor, false),
        "EditorJoinLines" => super::join_lines::join_lines(db, editor),
        "EditorSelectWord" => super::select_word::select_word(db, editor),
        "CommentByLineComment" => super::comment::comment_by_line_comment(db, editor),
        "CommentByBlockComment" => super::comment::comment_by_block_comment(db, editor),
        "OptimizeImports" => optimize_imports(db, editor),
        "EditorCompleteStatement" => complete_statement(db, editor),
        "GotoDeclaration" => super::navigation::goto_declaration(db, editor),
        "GotoTypeDeclaration" => super::navigation::goto_type_declaration(db, editor),
        "GotoSuperMethod" => super::navigation::goto_super(db, editor),
        "GotoImplementation" => super::navigation::goto_implementation(db, editor),
        "Cargo.RustfmtFile" => rustfmt_file(db, editor),
        "Cargo.RustfmtCargoProject" => rustfmt_cargo_project(db, editor),
        "EditorDelete" => delete_at_caret(db, editor),
        "ExpandLiveTemplateByTab" => super::live_templates::expand_by_tab(db, editor).map(drop),
        "EditorRight" => {
            move_caret_right(editor);
            Ok(())
        }
        other => match refactoring_action(other) {
            Some(handler) => perform_refactoring_action(db, editor, handler),
            None => Err(HookError::Unsupported(format!(
                "editor action `{other}` is not supported"
            ))),
        },
    }
}

/// `EditorDelete`: deletes the selection, else the character after the caret.
fn delete_at_caret(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    let range = match editor.selection_range().filter(|it| !it.is_empty()) {
        Some(selection) => selection,
        None => {
            let offset = editor.caret_offset();
            let Some(next) = editor.text()[usize::from(offset)..].chars().next() else {
                return Ok(());
            };
            TextRange::at(offset, TextSize::new(next.len_utf8() as u32))
        }
    };
    editor.remove_selection();
    editor
        .delete_string(range)
        .map_err(|error| failed(format!("cannot edit the document: {error}")))?;
    commit_editor(db, editor)
}

/// `EditorRight`: removes the selection and moves the caret to the next character.
fn move_caret_right(editor: &mut Editor) {
    editor.remove_selection();
    let offset = editor.caret_offset();
    if let Some(next) = editor.text()[usize::from(offset)..].chars().next() {
        editor.move_caret_to_offset(offset + TextSize::new(next.len_utf8() as u32));
    }
}

/// The refactoring handler behind the editor action `action_id`.
fn refactoring_action(action_id: &str) -> Option<&'static dyn RefactoringHandler> {
    match action_id {
        "Rust.RsConvertToNamedFields" => Some(&RsConvertToNamedFieldsAction),
        "Rust.RsConvertToTuple" => Some(&RsConvertToTupleAction),
        "Rust.RsExtractEnumVariant" => Some(&RsExtractEnumVariantAction),
        "Rust.RsExtractStructFields" => Some(&RsExtractStructFieldsAction),
        "Rust.RsExtractTrait" => Some(&RsExtractTraitHandler),
        _ => generate_action(action_id),
    }
}

/// The `Rust.Generate*` action `action_id`.
fn generate_action(action_id: &str) -> Option<&'static dyn RefactoringHandler> {
    static GENERATE_GETTER: LazyLock<GenerateGetterAction> = LazyLock::new(Default::default);
    match action_id {
        "Rust.GenerateConstructor" => Some(&GenerateConstructorAction),
        "Rust.GenerateGetter" => Some(&*GENERATE_GETTER),
        "Rust.GenerateSetter" => Some(&GenerateSetterAction),
        _ => None,
    }
}

/// Whether the editor action `action_id` is enabled at the caret, like `launchAnAction` checks
/// with `shouldBeEnabled`.
pub fn is_editor_action_enabled(
    db: &RoverDb,
    editor: &mut Editor,
    action_id: &str,
) -> HookResult<bool> {
    let handler: &dyn RefactoringHandler = match action_id {
        "ExpandLiveTemplateByTab" => return super::live_templates::can_expand_by_tab(db, editor),
        "ImplementMethods" => &ImplementMembersHandler,
        _ => refactoring_action(action_id).ok_or_else(|| {
            HookError::Unsupported(format!("editor action `{action_id}` is not supported"))
        })?,
    };
    commit_editor(db, editor)?;
    is_refactoring_available(db, editor, handler)
}

fn is_refactoring_available(
    db: &RoverDb,
    editor: &Editor,
    handler: &dyn RefactoringHandler,
) -> HookResult<bool> {
    let file = rs_file_base(db, editor)?;
    let root = file.syntax(db);
    Ok(
        find_element_at(&root, editor.caret_offset()).is_some_and(|token| {
            handler.is_available_on_element_in_editor_and_file(db, &token, editor, &file)
        }),
    )
}

/// `BaseRefactoringAction` performed in the editor: invokes `handler` if it is available at
/// the caret, else does nothing.
fn perform_refactoring_action(
    db: &RoverDb,
    editor: &mut Editor,
    handler: &dyn RefactoringHandler,
) -> HookResult<()> {
    commit_editor(db, editor)?;
    if !is_refactoring_available(db, editor, handler)? {
        return Ok(());
    }
    let file = rs_file_base(db, editor)?;
    let mut ui = MockRefactoringUi::new();
    let mut ctx = RefactoringContext::new(db, editor, file, &mut ui);
    handler.invoke(&mut ctx);
    ctx.commit()
        .map_err(|error| failed(format!("cannot apply the refactoring: {error}")))?;
    drop(ctx);
    let conflicts: Vec<String> = ui
        .shown_conflicts()
        .iter()
        .flatten()
        .map(|it| it.message.clone())
        .collect();
    if !conflicts.is_empty() {
        return Err(HookError::Conflicts(conflicts));
    }
    Ok(())
}

/// `SmartEnterAction`: completes the statement at the caret with the smart enter processor
/// of the language.
fn complete_statement(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    commit_editor(db, editor)?;
    let file =
        RsFile::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
    RsSmartEnterProcessor::new().process(db, editor, &file);
    commit_editor(db, editor)
}

/// `OptimizeImportsAction`: runs the import optimizers supporting the file.
fn optimize_imports(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    commit_editor(db, editor)?;
    let optimizer = RsImportOptimizer;
    let file = rs_file_base(db, editor)?;
    if !optimizer.supports(&file) {
        return Ok(());
    }
    let RsFileBase::File(file) = file else {
        return Ok(());
    };
    let mut ctx = ActionContext::new(db).with_editor(editor);
    optimizer.process_file(&mut ctx, &file);
    ctx.commit()
        .map_err(|error| failed(format!("cannot optimize imports: {error}")))
}

/// The platform `LineMover`, registered after the language movers: moves the selected lines
/// over the adjacent line.
fn line_mover_available(editor: &Editor, info: &mut MoveInfo, down: bool) -> bool {
    let text = editor.text();
    let line_index = LineIndex::new(text);
    let line_of = |offset: TextSize| line_index.line_col(offset).map_or(0, |it| it.line);
    let (start, end) = selection(editor);
    let start_line = line_of(start);
    let mut end_line = line_of(end) + 1;
    if end > start && line_index.line_col(end).is_some_and(|it| it.col == 0) {
        end_line -= 1;
    }
    let max = line_index
        .line_col(TextSize::of(text))
        .map_or(0, |it| if it.col == 0 { it.line } else { it.line + 1 });
    if start_line == 0 && !down || end_line >= max && down {
        return false;
    }
    let near = if down { end_line } else { start_line - 1 };
    info.to_move = Some(LineRange::new(start_line, end_line));
    info.to_move2 = Some(LineRange::new(near, near + 1));
    true
}

/// The offset of the start of `line`, or the end of the text for the line after the last,
/// `StatementUpDownMover.getLineStartSafeOffset`.
fn line_start_safe(text: &str, line: u32) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(line as usize - 1)
        .map_or(text.len(), |(index, _)| index + 1)
}

fn line_contains_non_spaces(text: &str, line: u32) -> bool {
    text.split('\n')
        .nth(line as usize)
        .is_some_and(|it| !it.trim().is_empty())
}

/// `MoverWrapper.indentLinesIn`: adjusts the indent of the non-blank lines of `range`.
fn indent_lines_in(db: &RoverDb, editor: &mut Editor, range: TextRange) -> HookResult<()> {
    let line_index = LineIndex::new(editor.text());
    let line_of = |offset: TextSize| line_index.line_col(offset).map_or(0, |it| it.line);
    let mut line1 = line_of(range.start());
    let mut line2 = line_of(range.end());
    while !line_contains_non_spaces(editor.text(), line1) && line1 < line2 {
        line1 += 1;
    }
    while !line_contains_non_spaces(editor.text(), line2) && line1 < line2 {
        line2 -= 1;
    }
    for line in line1..=line2 {
        let offset = line_start_safe(editor.text(), line);
        if offset >= editor.text().len() {
            break;
        }
        adjust_line_indent(db, editor, TextSize::new(offset as u32))
            .map_err(|error| failed(format!("cannot adjust the indent: {error}")))?;
    }
    Ok(())
}

/// `MoveStatementHandler` with `MoverWrapper.move`: the first mover available at the caret
/// swaps the source lines with the target lines, then reindents them.
fn move_statement(db: &RoverDb, editor: &mut Editor, down: bool) -> HookResult<()> {
    commit_editor(db, editor)?;
    let file = rs_file_base(db, editor)?;
    let mut info = MoveInfo::default();
    let mover = ALL_STATEMENT_UP_DOWN_MOVERS
        .iter()
        .find(|mover| mover.check_available(db, editor, &file, &mut info, down));
    if mover.is_none() && !line_mover_available(editor, &mut info, down) {
        return Ok(());
    }
    if info.to_move2.is_none() {
        return Ok(());
    }
    if let Some(mover) = mover {
        mover.before_move(db, editor, &mut info, down);
    }
    let (Some(to_move), Some(to_move2)) = (info.to_move.clone(), info.to_move2.clone()) else {
        return Ok(());
    };
    let text = editor.text().to_owned();
    let start = line_start_safe(&text, to_move.start_line);
    let end = line_start_safe(&text, to_move.end_line);
    let start2 = line_start_safe(&text, to_move2.start_line);
    let end2 = line_start_safe(&text, to_move2.end_line);
    let mut range1 = TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32));
    let mut range2 = TextRange::new(TextSize::new(start2 as u32), TextSize::new(end2 as u32));
    if (to_move.start_line, to_move.end_line) != (to_move2.start_line, to_move2.end_line)
        && range1 != range2
    {
        if start < end2 && start2 < end {
            return Err(failed(format!(
                "Cannot perform move: wrong move ranges {start}:{end} vs {start2}:{end2}"
            )));
        }
        let caret_relative = usize::from(editor.caret_offset()) as i64 - start as i64;
        let selection = editor.selection_range();
        let (first, second) = if start < start2 {
            ((start, end), (start2, end2))
        } else {
            ((start2, end2), (start, end))
        };
        let swapped = format!(
            "{}{}{}",
            &text[second.0..second.1],
            &text[first.1..second.0],
            &text[first.0..first.1]
        );
        editor
            .replace_string(
                TextRange::new(
                    TextSize::new(first.0 as u32),
                    TextSize::new(second.1 as u32),
                ),
                &swapped,
            )
            .map_err(|error| failed(format!("cannot move: {error}")))?;
        let (new1, new2) = if start < start2 {
            ((start, start + end2 - start2), (start + end2 - end, end2))
        } else {
            ((start2 + end - end2, end), (start2, start2 + end - start))
        };
        let mut ranges = [new1, new2];
        for index in 0..2 {
            let (range_start, range_end) = ranges[index];
            let text = editor.text();
            if range_start == range_end || text.as_bytes()[range_end - 1] != b'\n' {
                editor
                    .insert_string(TextSize::new(range_end as u32), "\n")
                    .map_err(|error| failed(format!("cannot move: {error}")))?;
                ranges[index].1 += 1;
                let other = 1 - index;
                if ranges[other].0 >= range_end {
                    ranges[other].0 += 1;
                    ranges[other].1 += 1;
                }
            }
        }
        range1 = TextRange::new(
            TextSize::new(ranges[0].0 as u32),
            TextSize::new(ranges[0].1 as u32),
        );
        range2 = TextRange::new(
            TextSize::new(ranges[1].0 as u32),
            TextSize::new(ranges[1].1 as u32),
        );
        if let Some(selection) = selection {
            let relative_start = usize::from(selection.start()).saturating_sub(start);
            let relative_end =
                (end - start).min(usize::from(selection.end()).saturating_sub(start));
            let base = usize::from(range2.start());
            editor.set_selection(
                TextSize::new((base + relative_start) as u32),
                TextSize::new((base + relative_end) as u32),
            );
        }
        let caret = (i64::from(u32::from(range2.start())) + caret_relative).max(0);
        editor.move_caret_to_offset(TextSize::new(caret as u32));
    }
    commit_editor(db, editor)?;
    info.range1 = Some(editor.create_range_marker(range1));
    info.range2 = Some(editor.create_range_marker(range2));
    if let Some(mover) = mover {
        let file = rs_file_base(db, editor)?;
        mover.after_move(db, editor, &file, &mut info, down);
        commit_editor(db, editor)?;
    }
    let marker_range = |editor: &Editor, id| editor.marker_range(id);
    if info.indent_target
        && let Some(range) = info.range2.and_then(|id| marker_range(editor, id))
    {
        indent_lines_in(db, editor, range)?;
    }
    if info.indent_source
        && let Some(range) = info.range1.and_then(|id| marker_range(editor, id))
    {
        indent_lines_in(db, editor, range)?;
    }
    commit_editor(db, editor)
}

/// The surround descriptors in the order of their registration.
fn surround_descriptors() -> [&'static dyn SurroundDescriptor; 2] {
    [
        &RsExpressionSurroundDescriptor,
        &RsStatementsSurroundDescriptor,
    ]
}

/// The selection, or the caret, the elements to surround are looked up in.
fn selection(editor: &Editor) -> (TextSize, TextSize) {
    editor
        .selection_range()
        .map_or((editor.caret_offset(), editor.caret_offset()), |it| {
            (it.start(), it.end())
        })
}

/// The class names of the surrounders applicable to the selection, as listed by
/// `SurroundWithHandler`.
pub fn surrounders(db: &RoverDb, editor: &Editor) -> HookResult<Vec<String>> {
    let file =
        RsFile::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
    let (start, end) = selection(editor);
    let mut result = Vec::new();
    for descriptor in surround_descriptors() {
        let elements = descriptor.get_elements_to_surround(db, &file, start, end);
        if elements.is_empty() {
            continue;
        }
        for surrounder in descriptor.get_surrounders() {
            if surrounder.is_applicable(db, &elements) {
                result.push(surrounder.class_name().to_owned());
            }
        }
    }
    Ok(result)
}

/// `SurroundWithHandler.invoke` with the surrounder of the class `surrounder`.
pub fn surround_with(db: &RoverDb, editor: &mut Editor, surrounder: &str) -> HookResult<()> {
    let file =
        RsFile::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
    let (start, end) = selection(editor);
    let mut target: Option<(&'static dyn Surrounder, Vec<_>)> = None;
    for descriptor in surround_descriptors() {
        let elements = descriptor.get_elements_to_surround(db, &file, start, end);
        if elements.is_empty() {
            continue;
        }
        if let Some(found) = descriptor
            .get_surrounders()
            .iter()
            .find(|it| it.class_name() == surrounder)
        {
            target = Some((*found, elements));
            break;
        }
    }
    let Some((surrounder, elements)) = target else {
        return Err(HookError::Unsupported(format!(
            "surrounder `{surrounder}` is not ported or has nothing to surround"
        )));
    };
    let mut ctx = ActionContext::new(db).with_editor(editor);
    let range = surrounder.surround_elements(&mut ctx, &elements);
    ctx.commit()
        .map_err(|error| failed(format!("cannot surround: {error}")))?;
    if let Some(range) = range {
        editor.remove_selection();
        editor.move_caret_to_offset(range.start());
        editor.set_selection(range.start(), range.end());
    }
    Ok(())
}

/// The "Inline" action: the first inline handler able to inline the target element.
fn inline(ctx: &mut RefactoringContext<'_>) -> HookResult<()> {
    let db = ctx.db;
    let root = ctx.file.syntax(db);
    let offset = ctx.editor.caret_offset();
    let token = find_element_at(&root, offset)
        .or_else(|| find_element_at(&root, offset.checked_sub(TextSize::new(1))?));
    if let Some(token) = &token
        && RsInlineFunctionHandler
            .is_available_on_element_in_editor_and_file(db, token, ctx.editor, &ctx.file)
    {
        RsInlineFunctionHandler.invoke(ctx);
        return Ok(());
    }
    let target = find_target_element(db, ctx.editor)
        .ok_or_else(|| failed("Cannot perform refactoring. There is no element to inline"))?;
    if RsInlineValueHandler.can_inline_element(db, &target) {
        RsInlineValueHandler.inline_element(ctx, &target);
        return Ok(());
    }
    if RsInlineTypeAliasHandler.can_inline_element(db, &target)
        && let Some(type_alias) = target.cast::<PsiNode<RsTypeAlias>>()
    {
        RsInlineTypeAliasHandler.inline_element(ctx, &type_alias);
        return Ok(());
    }
    Err(failed(
        "Cannot perform refactoring. The element cannot be inlined",
    ))
}

/// The `mode` option of the "Inline" action, `withMockInlineValueMode`.
fn inline_value_mode(options: &serde_json::Value) -> HookResult<Option<InlineValueMode>> {
    let Some(mode) = options.get("mode") else {
        return Ok(None);
    };
    match mode.as_str() {
        Some("InlineThisOnly") => Ok(Some(InlineValueMode::InlineThisOnly)),
        Some("InlineAllAndKeepOriginal") => Ok(Some(InlineValueMode::InlineAllAndKeepOriginal)),
        Some("InlineAllAndRemoveOriginal") => Ok(Some(InlineValueMode::InlineAllAndRemoveOriginal)),
        _ => Err(failed(format!("unknown inline value mode {mode}"))),
    }
}

/// The "Move" action on top level items, either into the module at the `/*target*/` marker of
/// `target_file` (`MOVE_TARGET_MOD_KEY`) or into the file at `target_file_path`, created when
/// missing (`MOVE_TARGET_FILE_PATH_KEY`).
const TARGET_MARKER: &str = "/*target*/";

fn move_top_level_items(
    ctx: &mut RefactoringContext<'_>,
    options: &serde_json::Value,
) -> HookResult<()> {
    let db = ctx.db;
    if let Some(target_file_path) = options.get("target_file_path") {
        let target_file_path = target_file_path
            .as_str()
            .ok_or_else(|| failed("`target_file_path` is not a string"))?;
        let file = rs_file_base(db, ctx.editor)?;
        ctx.file = file.clone();
        file.syntax(db).tree_root().user_data().put(
            &MOVE_TARGET_FILE_PATH_KEY,
            rover_base::vfs::VfsPath::parse(target_file_path),
        );
        return perform_move_at_caret(ctx);
    }
    let target_file = options
        .get("target_file")
        .and_then(|it| it.as_str())
        .ok_or_else(|| failed("no `target_file` option"))?;
    let target_path = rover_base::vfs::VfsPath::parse(target_file);
    let target_id = db
        .vfs()
        .file_id(&target_path)
        .ok_or_else(|| failed(format!("no file {target_file}")))?;
    let text = db.file_text(target_id).unwrap_or_default();
    let offset = text
        .find(TARGET_MARKER)
        .ok_or_else(|| failed("no `/*target*/` marker"))?;
    // `extractMultipleMarkerOffsets` removes the marker from the file.
    let mut change = Change::new();
    change.set_file_text(target_path, text.replacen(TARGET_MARKER, "", 1));
    db.apply_change(change)
        .map_err(|error| failed(format!("cannot remove the target marker: {error}")))?;
    ctx.editor.sync_with_db(db);
    let target_root = db
        .rust_syntax(target_id)
        .ok_or_else(|| failed("the target is not a Rust file"))?;
    let target_mod = match find_element_at(&target_root, TextSize::new(offset as u32)) {
        Some(token) => token
            .parent_ancestors()
            .find_map(|node| AnyRsMod::from_psi_node(PsiNode::new(RsNode::from(node)))),
        None => AnyRsMod::from_psi_node(PsiNode::new(RsNode::from(target_root))),
    }
    .ok_or_else(|| failed("no module at the `/*target*/` marker"))?;
    let file = rs_file_base(db, ctx.editor)?;
    ctx.file = file.clone();
    file.syntax(db)
        .tree_root()
        .user_data()
        .put(&MOVE_TARGET_MOD_KEY, target_mod);
    perform_move_at_caret(ctx)
}

/// `MoveHandler`: the handler is tried on the leaf at the caret and its ancestors.
fn perform_move_at_caret(ctx: &mut RefactoringContext<'_>) -> HookResult<()> {
    let db = ctx.db;
    let file = ctx.file.clone();
    let root = file.syntax(db);
    let caret = ctx.editor.caret_offset();
    let Some(token) = find_element_at(&root, caret)
        .or_else(|| find_element_at(&root, caret.checked_sub(TextSize::new(1))?))
    else {
        return Err(failed("Move is not available at the caret"));
    };
    if RsMoveTopLevelItemsHandler.try_to_move_leaf(ctx, &token) {
        return Ok(());
    }
    for node in token.parent_ancestors() {
        let element = PsiNode::new(RsNode::from(node));
        if RsMoveTopLevelItemsHandler.try_to_move(ctx, &element) {
            return Ok(());
        }
    }
    Err(failed("Move is not available at the caret"))
}

/// The mock extract function dialog of `RsExtractFunctionTest`: answers with the `name` and
/// `public` options, deselecting the `no_selected` parameters and forcing the mutability of
/// the `mutability_override` ones.
/// The mocked change signature dialog of `withMockChangeFunctionSignature`: applies the
/// `edits` of the options to the signature, in order:
/// - `{"name": "bar"}`, `{"visibility": "pub"}` (`""` for none), `{"returnType": "u32"}`,
///   `{"isAsync": true}`, `{"isUnsafe": false}`;
/// - `{"add": parameter, "index": 1}` (at the end without `index`), `{"set": parameter,
///   "index": 0}`, `{"removeAt": 0}`, `{"removeLast": true}`, `{"clear": true}`,
///   `{"swap": [0, 1]}`, `{"copy": 1, "index": 0}`, `{"pattern": "x", "index": 0}` and
///   `{"type": "u32", "index": 0}`;
///
/// where a parameter is `{"pattern": "x", "type": "u32", "defaultValue": "1"}`.
fn change_signature_ui(options: &serde_json::Value) -> HookResult<MockRefactoringUi> {
    let edits = options
        .get("edits")
        .and_then(|it| it.as_array())
        .cloned()
        .ok_or_else(|| failed("no `edits` option"))?;
    Ok(MockRefactoringUi::new().with_responder(move |data| {
        let RefactoringPrepareData::ChangeSignature(data) = data else {
            panic!("unexpected `{}` refactoring step", data.kind_name());
        };
        let mut input = data.unchanged_input();
        for edit in &edits {
            apply_change_signature_edit(&mut input, edit);
        }
        Some(RefactoringUserInput::ChangeSignature(input))
    }))
}

fn apply_change_signature_edit(input: &mut ChangeSignatureInput, edit: &serde_json::Value) {
    let string = |key: &str| edit.get(key).and_then(|it| it.as_str()).map(str::to_owned);
    let index = || {
        edit.get("index")
            .and_then(|it| it.as_u64())
            .map(|it| it as usize)
    };
    let parameter = |value: &serde_json::Value| ChangeSignatureParameter {
        old_index: None,
        pattern: value["pattern"].as_str().unwrap_or_default().to_owned(),
        ty: value["type"].as_str().unwrap_or_default().to_owned(),
        default_value: value["defaultValue"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    };
    let parameters = &mut input.parameters;
    if let Some(name) = string("name") {
        input.name = name;
    } else if let Some(visibility) = string("visibility") {
        input.visibility = visibility;
    } else if let Some(return_type) = string("returnType") {
        input.return_type = return_type;
    } else if let Some(is_async) = edit.get("isAsync").and_then(|it| it.as_bool()) {
        input.is_async = is_async;
    } else if let Some(is_unsafe) = edit.get("isUnsafe").and_then(|it| it.as_bool()) {
        input.is_unsafe = is_unsafe;
    } else if let Some(added) = edit.get("add") {
        let index = index().unwrap_or(parameters.len());
        parameters.insert(index, parameter(added));
    } else if let Some(value) = edit.get("set") {
        let index = index().expect("`set` needs an index");
        parameters[index] = parameter(value);
    } else if let Some(index) = edit.get("removeAt").and_then(|it| it.as_u64()) {
        parameters.remove(index as usize);
    } else if edit.get("removeLast").is_some() {
        parameters.pop();
    } else if edit.get("clear").is_some() {
        parameters.clear();
    } else if let Some([a, b]) = edit
        .get("swap")
        .and_then(|it| it.as_array())
        .map(Vec::as_slice)
    {
        parameters.swap(
            a.as_u64().unwrap_or_default() as usize,
            b.as_u64().unwrap_or_default() as usize,
        );
    } else if let Some(from) = edit.get("copy").and_then(|it| it.as_u64()) {
        let index = index().expect("`copy` needs an index");
        parameters[index] = parameters[from as usize].clone();
    } else if let Some(pattern) = string("pattern") {
        parameters[index().expect("`pattern` needs an index")].pattern = pattern;
    } else if let Some(ty) = string("type") {
        parameters[index().expect("`type` needs an index")].ty = ty;
    } else {
        panic!("unknown change signature edit {edit}");
    }
}

fn extract_function_ui(options: &serde_json::Value) -> HookResult<MockRefactoringUi> {
    let name = options
        .get("name")
        .and_then(|it| it.as_str())
        .ok_or_else(|| failed("no `name` option"))?
        .to_owned();
    let public = options
        .get("public")
        .and_then(|it| it.as_bool())
        .unwrap_or(false);
    let no_selected: Vec<String> = options
        .get("no_selected")
        .and_then(|it| it.as_array())
        .into_iter()
        .flatten()
        .filter_map(|it| it.as_str().map(str::to_owned))
        .collect();
    let mutability_override: Vec<(String, bool)> = options
        .get("mutability_override")
        .and_then(|it| it.as_object())
        .into_iter()
        .flatten()
        .filter_map(|(name, mutable)| Some((name.clone(), mutable.as_bool()?)))
        .collect();
    Ok(MockRefactoringUi::new().with_responder(move |data| {
        let RefactoringPrepareData::ExtractFunction(data) = data else {
            panic!("unexpected `{}` refactoring step", data.kind_name());
        };
        fn parameter<'a>(
            parameters: &'a mut [ExtractFunctionParameter],
            name: &str,
        ) -> &'a mut ExtractFunctionParameter {
            parameters
                .iter_mut()
                .find(|it| it.name == name)
                .unwrap_or_else(|| panic!("no parameter `{name}` to extract"))
        }
        let mut parameters = data.parameters.clone();
        for name in &no_selected {
            parameter(&mut parameters, name).selected = false;
        }
        for (name, mutable) in &mutability_override {
            parameter(&mut parameters, name).is_mutable = *mutable;
        }
        Some(RefactoringUserInput::ExtractFunction(
            ExtractFunctionInput {
                name: name.clone(),
                visibility: if public {
                    FunctionVisibility::Public
                } else {
                    FunctionVisibility::Private
                },
                parameters,
            },
        ))
    }))
}

/// `RenameProcessor` with the Rust rename processors: renames `target` to `new_name` together
/// with the elements its processor adds and the references to them in the project,
/// `myFixture.renameElement(element, newName, searchInComments, _)`. With
/// `search_in_comments`, the occurrences of the old names in comments and string literals are
/// replaced too, `RenameUtil.renameNonCodeUsages`.
pub fn rename(
    db: &RoverDb,
    editor: Option<&mut Editor>,
    target: RenameTarget,
    new_name: &str,
    search_in_comments: bool,
) -> HookResult<()> {
    let processor = RsRenameProcessor;
    let directory_processor = RsDirectoryRenameProcessor::default();
    let scope = SearchScope::Global(GlobalSearchScope::Project);
    let mut all_renames = AllRenames::default();
    if directory_processor.can_process_element(db, &target) {
        all_renames.insert(target.clone(), new_name.to_owned());
        directory_processor.prepare_renaming(db, &target, new_name, &mut all_renames);
    } else if let RenameTarget::Directory(_) = &target {
        all_renames.insert(target.clone(), new_name.to_owned());
    } else {
        let target = processor.substitute_element_to_rename(db, &target, None);
        let mut conflicts = Vec::new();
        processor.find_existing_name_conflicts(db, &target, new_name, &mut conflicts);
        if !conflicts.is_empty() {
            return Err(HookError::Conflicts(
                conflicts.into_iter().map(|it| it.message).collect(),
            ));
        }
        processor.prepare_renaming_with_scope(db, &target, new_name, &mut all_renames, &scope);
        processor.prepare_renaming(db, &target, new_name, &mut all_renames);
    }
    let mut ctx = ActionContext::new(db);
    if let Some(editor) = editor {
        commit_editor(db, editor)?;
        ctx = ctx.with_editor(editor);
    }
    let usages: Vec<Vec<UsageInfo>> = all_renames
        .keys()
        .map(|target| {
            processor
                .find_references(db, target, &scope, search_in_comments)
                .into_iter()
                .map(|reference| UsageInfo::from_reference(db, reference))
                .collect()
        })
        .collect();
    if search_in_comments {
        let mut edits: IndexMap<FileId, TextEditBuilder> = IndexMap::new();
        for ((target, name), usages) in all_renames.iter().zip(&usages) {
            for (file, range) in usages_in_strings_and_comments(db, target, usages) {
                edits.entry(file).or_default().replace(range, name.clone());
            }
        }
        for (file, edit) in edits {
            let edit = edit
                .finish()
                .map_err(|error| failed(format!("cannot rename in comments: {error}")))?;
            ctx.transaction
                .add_file_edit(file, edit)
                .map_err(|error| failed(format!("cannot rename in comments: {error}")))?;
        }
    }
    for ((target, name), usages) in all_renames.iter().zip(&usages) {
        processor
            .rename_element(db, &mut ctx.transaction, target, name, usages)
            .map_err(|error| failed(format!("cannot rename: {error}")))?;
    }
    ctx.commit()
        .map_err(|error| failed(format!("cannot apply the rename: {error}")))
}

/// `RsMoveFilesOrDirectoriesDialog.doPerformMove` after `RsMoveFilesOrDirectoriesHandler
/// .adjustForMove`: moves the files and directories `elements` into `target_directory`. Returns
/// the messages of the conflicts that stopped the refactoring, like
/// `BaseRefactoringProcessor.ConflictsInTestsException`.
///
/// `accept_dialogs` answers OK to the dialogs asking whether to continue, which the engine
/// reports as conflicts too; errors (`IncorrectOperationException`) fail.
pub fn move_files(
    db: &RoverDb,
    elements: &[VfsPath],
    target_directory: &VfsPath,
    search_for_references: bool,
    accept_dialogs: bool,
) -> HookResult<Vec<String>> {
    let vfs = db.vfs();
    let elements: Vec<FileOrDirectory> = elements
        .iter()
        .map(|path| {
            let is_directory = vfs.file_id(path).is_some_and(|it| vfs.is_directory(it));
            if is_directory {
                FileOrDirectory::Directory(path.clone())
            } else {
                FileOrDirectory::File(path.clone())
            }
        })
        .collect();
    let file = elements
        .first()
        .and_then(|it| it.adjust_for_move(db))
        .ok_or_else(|| failed("the elements cannot be moved"))?;
    let file_id = file
        .psi()
        .file_id()
        .ok_or_else(|| failed("the moved file has no file id"))?;
    let mut editor =
        Editor::for_file(db, file_id).ok_or_else(|| failed("cannot open the moved file"))?;
    let mut ui =
        MockRefactoringUi::new().respond(RefactoringUserInput::MoveFiles(MoveFilesInput {
            target_dir: target_directory.url(),
            search_for_references,
        }));
    if accept_dialogs {
        ui = ui.ignoring_conflicts();
    }
    let mut ctx = RefactoringContext::new(db, &mut editor, RsFileBase::File(file), &mut ui);
    RsMoveFilesOrDirectoriesHandler.do_move(
        &mut ctx,
        &elements,
        Some(FileOrDirectory::Directory(target_directory.clone())),
        None,
    );
    ctx.commit()
        .map_err(|error| failed(format!("cannot apply the refactoring: {error}")))?;
    drop(ctx);
    if let Some(hint) = editor.error_hints().first() {
        return Err(failed(hint.text.clone()));
    }
    Ok(ui
        .shown_conflicts()
        .iter()
        .flatten()
        .map(|it| it.message.clone())
        .collect())
}

pub fn refactor(db: &RoverDb, editor: &mut Editor, request: &RefactoringRequest) -> HookResult<()> {
    commit_editor(db, editor)?;
    if request.kind == "rename" {
        let new_name = request
            .options
            .get("new_name")
            .and_then(|it| it.as_str())
            .ok_or_else(|| failed("no `new_name` option"))?;
        let target = find_target_element(db, editor)
            .ok_or_else(|| failed("no element to rename at the caret"))?;
        let search_in_comments = request
            .options
            .get("search_in_comments")
            .and_then(|it| it.as_bool())
            .unwrap_or(false);
        return rename(
            db,
            Some(editor),
            RenameTarget::Element(target),
            new_name,
            search_in_comments,
        );
    }
    let file = rs_file_base(db, editor)?;
    let hints_before = editor.error_hints().len();
    let chooser = match request.kind.as_str() {
        "implement_members" => Some(MockTraitMemberChooser::from_options(&request.options)?),
        _ => None,
    };
    let struct_member_chooser = match request.kind.as_str() {
        "generate" => Some(MockStructMemberChooser::from_options(&request.options)?),
        _ => None,
    };
    let expression_chooser = match request.kind.as_str() {
        "introduce_variable" | "introduce_parameter" => {
            Some(MockExpressionChooser::from_options(&request.options)?)
        }
        _ => None,
    };
    let constant_chooser = match request.kind.as_str() {
        "introduce_constant" => Some(MockIntroduceConstantChooser::from_options(
            &request.options,
        )?),
        _ => None,
    };
    let mut ui = match (request.kind.as_str(), &chooser, &expression_chooser) {
        ("introduce_constant", _, _) => constant_chooser
            .as_ref()
            .map(MockIntroduceConstantChooser::ui)
            .unwrap_or_else(MockRefactoringUi::new),
        ("extract_function", _, _) => extract_function_ui(&request.options)?,
        ("change_signature", _, _) => change_signature_ui(&request.options)?,
        ("extract_struct_fields", _, _) => extract_struct_fields_ui(&request.options),
        ("generate", _, _) => struct_member_chooser
            .as_ref()
            .map(MockStructMemberChooser::ui)
            .unwrap_or_else(MockRefactoringUi::new),
        (_, Some(chooser), _) => chooser.ui(),
        (_, _, Some(chooser)) => chooser.ui(),
        _ => MockRefactoringUi::new(),
    };
    let mut ctx = RefactoringContext::new(db, editor, file, &mut ui);
    match request.kind.as_str() {
        "inline" => match inline_value_mode(&request.options)? {
            Some(mode) => {
                let mut result = Ok(());
                with_mock_inline_value_mode(mode, || result = inline(&mut ctx));
                result?
            }
            None => inline(&mut ctx)?,
        },
        "move_top_level_items" => move_top_level_items(&mut ctx, &request.options)?,
        "extract_function" => RsExtractFunctionHandler.invoke(&mut ctx),
        "change_signature" => {
            rover_ide::refactoring::change_signature::RsChangeSignatureHandler.invoke(&mut ctx)
        }
        "implement_members" => implement_members(&mut ctx),
        "introduce_variable" => RsIntroduceVariableHandler.invoke(&mut ctx),
        "introduce_parameter" => RsIntroduceParameterHandler.invoke(&mut ctx),
        "introduce_constant" => RsIntroduceConstantHandler.invoke(&mut ctx),
        "extract_struct_fields" => extract_struct_fields(&mut ctx),
        "generate" => generate(&mut ctx, &request.options)?,
        "rename" => super::rename::rename(&mut ctx, &request.options)?,
        other => {
            return Err(HookError::Unsupported(format!(
                "refactoring `{other}` is not supported"
            )));
        }
    }
    if let Some(chooser) = &chooser {
        chooser.check()?;
    }
    if let Some(chooser) = &expression_chooser {
        chooser.check()?;
    }
    if let Some(chooser) = &struct_member_chooser {
        chooser.check()?;
    }
    if let Some(chooser) = &constant_chooser {
        chooser.check()?;
    }
    ctx.commit()
        .map_err(|error| failed(format!("cannot apply the refactoring: {error}")))?;
    drop(ctx);
    if !ui.shown_conflicts().is_empty() {
        let conflicts: Vec<String> = ui
            .shown_conflicts()
            .iter()
            .flatten()
            .map(|it| it.message.clone())
            .collect();
        return Err(HookError::Conflicts(conflicts));
    }
    if let Some(hint) = editor.error_hints().get(hints_before) {
        return Err(failed(hint.text.clone()));
    }
    Ok(())
}

/// `performEditorAction("ImplementMethods")`: `ImplementMembersHandler` at the caret, a no-op
/// when the action is disabled.
fn implement_members(ctx: &mut RefactoringContext<'_>) {
    let root = ctx.file.syntax(ctx.db);
    let Some(token) = find_element_at(&root, ctx.editor.caret_offset()) else {
        return;
    };
    if ImplementMembersHandler
        .is_available_on_element_in_editor_and_file(ctx.db, &token, ctx.editor, &ctx.file)
    {
        ImplementMembersHandler.invoke(ctx);
    }
}

/// `performEditorAction(generateId)` of `RsGenerateBaseTest.doTest`, with the options
/// `{"action": "Rust.GenerateGetter", "chooser": [...]}`: the generate action at the caret, a
/// no-op when the action is disabled.
fn generate(ctx: &mut RefactoringContext<'_>, options: &serde_json::Value) -> HookResult<()> {
    let action_id = options
        .get("action")
        .and_then(|it| it.as_str())
        .ok_or_else(|| failed("no `action` option"))?;
    let handler = generate_action(action_id).ok_or_else(|| {
        HookError::Unsupported(format!("generate action `{action_id}` is not supported"))
    })?;
    let root = ctx.file.syntax(ctx.db);
    let Some(token) = find_element_at(&root, ctx.editor.caret_offset()) else {
        return Ok(());
    };
    if handler.is_available_on_element_in_editor_and_file(ctx.db, &token, ctx.editor, &ctx.file) {
        handler.invoke(ctx);
    }
    Ok(())
}

/// A row of the mocked struct member chooser.
#[derive(Debug, Clone, serde::Deserialize)]
struct StructMemberRow {
    member: String,
    is_selected: bool,
}

/// `withMockStructMemberChooserUi` of `RsGenerateBaseTest.doTest`: when shown, the chooser must
/// offer exactly the expected members; it answers with the members the test selects.
struct MockStructMemberChooser {
    rows: Rc<Vec<StructMemberRow>>,
    /// The first failed assertion of the chooser, if any.
    error: Rc<RefCell<Option<String>>>,
}

impl MockStructMemberChooser {
    fn from_options(options: &serde_json::Value) -> HookResult<MockStructMemberChooser> {
        let rows = options
            .get("chooser")
            .cloned()
            .ok_or_else(|| failed("no `chooser` option"))?;
        let rows: Vec<StructMemberRow> = serde_json::from_value(rows)
            .map_err(|error| failed(format!("malformed `chooser` option: {error}")))?;
        Ok(MockStructMemberChooser {
            rows: Rc::new(rows),
            error: Rc::default(),
        })
    }

    fn ui(&self) -> MockRefactoringUi {
        let rows = self.rows.clone();
        let error = self.error.clone();
        MockRefactoringUi::new().with_responder(move |data| {
            let RefactoringPrepareData::MemberChooser(data) = data else {
                error.borrow_mut().get_or_insert_with(|| {
                    format!("unexpected `{}` refactoring step", data.kind_name())
                });
                return None;
            };
            let expected_all: Vec<&str> = rows.iter().map(|it| it.member.as_str()).collect();
            let all: Vec<&str> = data.members.iter().map(|it| it.label.as_str()).collect();
            if expected_all != all {
                error.borrow_mut().get_or_insert_with(|| {
                    format!("chooser members differ\nexpected: {expected_all:?}\nactual:   {all:?}")
                });
                return None;
            }
            let selected = data
                .members
                .iter()
                .filter(|member| {
                    rows.iter()
                        .any(|row| row.is_selected && row.member == member.label)
                })
                .map(|member| member.id)
                .collect();
            Some(RefactoringUserInput::MemberChooser(MemberChooserInput {
                selected,
            }))
        })
    }

    fn check(&self) -> HookResult<()> {
        match self.error.borrow().clone() {
            Some(error) => Err(failed(error)),
            None => Ok(()),
        }
    }
}

/// The mocks of `RsExtractStructFieldsTest.doAvailableTest`, with the options
/// `{"name": "S1", "selected": ["a", "b"]}`: the struct member chooser selects the fields whose
/// argument identifier is in `selected` and the struct name dialog answers `name`.
fn extract_struct_fields_ui(options: &serde_json::Value) -> MockRefactoringUi {
    let name = options
        .get("name")
        .and_then(|it| it.as_str())
        .unwrap_or_default()
        .to_owned();
    let selected: Vec<String> = options
        .get("selected")
        .and_then(|it| it.as_array())
        .into_iter()
        .flatten()
        .filter_map(|it| it.as_str().map(str::to_owned))
        .collect();
    MockRefactoringUi::new().with_responder(move |data| match data {
        RefactoringPrepareData::MemberChooser(data) => {
            let selected = data
                .members
                .iter()
                .filter(|member| {
                    // `StructMember.dialogRepresentation`: `argumentIdentifier: type`.
                    let argument_identifier = member
                        .label
                        .split_once(": ")
                        .map_or(member.label.as_str(), |(it, _)| it);
                    selected.iter().any(|it| it == argument_identifier)
                })
                .map(|member| member.id)
                .collect();
            Some(RefactoringUserInput::MemberChooser(MemberChooserInput {
                selected,
            }))
        }
        RefactoringPrepareData::ExtractStructFields(_) => {
            Some(RefactoringUserInput::ExtractStructFields(
                ExtractStructFieldsInput { name: name.clone() },
            ))
        }
        data => panic!("unexpected `{}` refactoring step", data.kind_name()),
    })
}

/// `performEditorAction("Rust.RsExtractStructFields")` with the mocked UI: a no-op when the
/// action is disabled at the caret.
fn extract_struct_fields(ctx: &mut RefactoringContext<'_>) {
    let root = ctx.file.syntax(ctx.db);
    let Some(token) = find_element_at(&root, ctx.editor.caret_offset()) else {
        return;
    };
    if RsExtractStructFieldsAction
        .is_available_on_element_in_editor_and_file(ctx.db, &token, ctx.editor, &ctx.file)
    {
        RsExtractStructFieldsAction.invoke(ctx);
    }
}

thread_local! {
    static MOCK_TRAIT_MEMBER_CHOOSER: RefCell<Option<MockTraitMemberChooser>> =
        const { RefCell::new(None) };
}

/// `withMockTraitMemberChooser(mock) { ... }` for the actions run by `f` outside of the
/// `implement_members` refactoring, like the quick fixes: `chooser` is the `chooser` option of
/// that refactoring; the chooser must be shown once.
pub fn with_mock_trait_member_chooser(
    chooser: serde_json::Value,
    f: impl FnOnce(),
) -> HookResult<()> {
    let chooser = MockTraitMemberChooser::from_options(&serde_json::json!({ "chooser": chooser }))?;
    MOCK_TRAIT_MEMBER_CHOOSER.set(Some(chooser));
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            MOCK_TRAIT_MEMBER_CHOOSER.set(None);
        }
    }
    let reset = Reset;
    f();
    let chooser = MOCK_TRAIT_MEMBER_CHOOSER.take();
    drop(reset);
    chooser.map_or(Ok(()), |it| it.check())
}

/// The UI of the trait member chooser mocked by [`with_mock_trait_member_chooser`], if any.
pub fn mock_trait_member_chooser_ui() -> Option<MockRefactoringUi> {
    MOCK_TRAIT_MEMBER_CHOOSER.with_borrow(|it| it.as_ref().map(MockTraitMemberChooser::ui))
}

/// A row of the mocked trait member chooser.
#[derive(Debug, Clone, serde::Deserialize)]
struct ChooserRow {
    member: String,
    by_default: bool,
    is_selected: bool,
}

/// `withMockTraitMemberChooser` of `ImplementMembersHandlerTest.doTest`: the chooser must be
/// shown once, offering exactly the expected members and preselecting the expected ones; it
/// answers with the members the test selects.
struct MockTraitMemberChooser {
    /// The expected rows with the members to select; `None` selects all members without
    /// checking them, `withMockTraitMemberChooser({ _, all, _ -> all })`.
    rows: Option<Rc<Vec<ChooserRow>>>,
    /// `None` until the chooser is shown, then the outcome of its assertions.
    outcome: Rc<RefCell<Option<Result<(), String>>>>,
}

impl MockTraitMemberChooser {
    fn from_options(options: &serde_json::Value) -> HookResult<MockTraitMemberChooser> {
        let rows = options
            .get("chooser")
            .cloned()
            .ok_or_else(|| failed("no `chooser` option"))?;
        let rows = if rows == "all" {
            None
        } else {
            let rows: Vec<ChooserRow> = serde_json::from_value(rows)
                .map_err(|error| failed(format!("malformed `chooser` option: {error}")))?;
            Some(Rc::new(rows))
        };
        Ok(MockTraitMemberChooser {
            rows,
            outcome: Rc::default(),
        })
    }

    fn ui(&self) -> MockRefactoringUi {
        let rows = self.rows.clone();
        let outcome = self.outcome.clone();
        MockRefactoringUi::new().with_responder(move |data| {
            let mut outcome = outcome.borrow_mut();
            let RefactoringPrepareData::MemberChooser(data) = data else {
                *outcome = Some(Err(format!(
                    "unexpected `{}` refactoring step",
                    data.kind_name()
                )));
                return None;
            };
            if outcome.is_some() {
                *outcome = Some(Err("the trait member chooser was shown twice".to_owned()));
                return None;
            }
            let Some(rows) = &rows else {
                *outcome = Some(Ok(()));
                let selected = data.members.iter().map(|member| member.id).collect();
                return Some(RefactoringUserInput::MemberChooser(MemberChooserInput { selected }));
            };
            let expected_all: Vec<&str> = rows.iter().map(|it| it.member.as_str()).collect();
            let all: Vec<&str> = data.members.iter().map(|it| it.label.as_str()).collect();
            if expected_all != all {
                *outcome = Some(Err(format!(
                    "chooser members differ\nexpected: {expected_all:?}\nactual:   {all:?}"
                )));
                return None;
            }
            let expected_by_default: Vec<&str> = rows
                .iter()
                .filter(|it| it.by_default)
                .map(|it| it.member.as_str())
                .collect();
            let by_default: Vec<&str> = data
                .members
                .iter()
                .filter(|it| it.selected_by_default)
                .map(|it| it.label.as_str())
                .collect();
            if expected_by_default != by_default {
                *outcome = Some(Err(format!(
                    "members selected by default differ\nexpected: {expected_by_default:?}\nactual:   {by_default:?}"
                )));
                return None;
            }
            *outcome = Some(Ok(()));
            let selected = data
                .members
                .iter()
                .filter(|member| {
                    rows.iter()
                        .any(|row| row.is_selected && row.member == member.label)
                })
                .map(|member| member.id)
                .collect();
            Some(RefactoringUserInput::MemberChooser(MemberChooserInput {
                selected,
            }))
        })
    }

    fn check(&self) -> HookResult<()> {
        match self.outcome.borrow().clone() {
            None => Err(failed("Selector was not called")),
            Some(outcome) => outcome.map_err(failed),
        }
    }
}

/// The mocks of `RsIntroduceConstantTest.doTest`, with the options
/// `{"expression": "5 + 5", "replaceAll": false, "candidates": ["fn foo", "file"], "target": 0}`:
/// the target chooser answers with the expression whose text is `expression`, the first one if
/// `expression` is null; the occurrences chooser replaces all occurrences if `replaceAll` is set
/// and only the chosen expression otherwise; the insertion point chooser must offer exactly
/// `candidates` and answers with the `target`-th one.
struct MockIntroduceConstantChooser {
    expression: Option<String>,
    replace_all: bool,
    candidates: Rc<Vec<String>>,
    target: usize,
    /// The first assertion of the mock that failed.
    error: Rc<RefCell<Option<String>>>,
}

impl MockIntroduceConstantChooser {
    fn from_options(options: &serde_json::Value) -> HookResult<MockIntroduceConstantChooser> {
        let candidates = options
            .get("candidates")
            .cloned()
            .ok_or_else(|| failed("no `candidates` option"))?;
        let candidates: Vec<String> = serde_json::from_value(candidates)
            .map_err(|error| failed(format!("malformed `candidates` option: {error}")))?;
        let target = options
            .get("target")
            .and_then(|it| it.as_u64())
            .ok_or_else(|| failed("no `target` option"))? as usize;
        let expression = options
            .get("expression")
            .and_then(|it| it.as_str())
            .map(str::to_owned);
        let replace_all = options
            .get("replaceAll")
            .and_then(|it| it.as_bool())
            .unwrap_or(false);
        Ok(MockIntroduceConstantChooser {
            expression,
            replace_all,
            candidates: Rc::new(candidates),
            target,
            error: Rc::default(),
        })
    }

    fn ui(&self) -> MockRefactoringUi {
        let expression = self.expression.clone();
        let replace_all = self.replace_all;
        let candidates = self.candidates.clone();
        let target = self.target;
        let error = self.error.clone();
        MockRefactoringUi::new().with_responder(move |data| {
            let fail = |message: String| {
                error.borrow_mut().get_or_insert(message);
                None
            };
            let RefactoringPrepareData::ExpressionChooser(data) = data else {
                return fail(format!("unexpected `{}` refactoring step", data.kind_name()));
            };
            let selected = match data.step {
                ExpressionChooserStep::TargetExpression => {
                    let chosen = match &expression {
                        Some(expression) => data
                            .candidates
                            .iter()
                            .find(|it| it.label == *expression),
                        None => data.candidates.first(),
                    };
                    match chosen {
                        Some(candidate) => candidate.id,
                        None => {
                            return fail(format!(
                                "Expression '{}' not found",
                                expression.as_deref().unwrap_or_default()
                            ));
                        }
                    }
                }
                ExpressionChooserStep::Occurrences => {
                    let index = usize::from(replace_all);
                    match data.candidates.get(index) {
                        Some(candidate) => candidate.id,
                        None => return fail("malformed occurrences chooser".to_owned()),
                    }
                }
                ExpressionChooserStep::Scope => {
                    let labels: Vec<&str> =
                        data.candidates.iter().map(|it| it.label.as_str()).collect();
                    if labels != *candidates {
                        return fail(format!(
                            "insertion candidates differ\nexpected: {candidates:?}\nactual:   {labels:?}"
                        ));
                    }
                    match data.candidates.get(target) {
                        Some(candidate) => candidate.id,
                        None => {
                            return fail(format!(
                                "no insertion candidate #{target} among {labels:?}"
                            ));
                        }
                    }
                }
                step => return fail(format!("unexpected expression chooser step {step:?}")),
            };
            Some(RefactoringUserInput::ExpressionChooser(
                ExpressionChooserInput { selected },
            ))
        })
    }

    fn check(&self) -> HookResult<()> {
        match self.error.borrow().clone() {
            Some(error) => Err(failed(error)),
            None => Ok(()),
        }
    }
}

/// `withMockTargetExpressionChooser` of `RsIntroduceVariableHandlerTest.doTest` and
/// `RsIntroduceParameterTest.doTest`, with the options
/// `{"expressions": ["10", "5 + 10"], "target": 1, "replaceAll": true, "method": 0}`: the target
/// chooser must offer exactly `expressions` and answers with the `target`-th one; the
/// occurrences chooser replaces all occurrences if `replaceAll` is set and only the chosen
/// expression otherwise; the enclosing function chooser answers with the `method`-th function,
/// the first one by default. The target chooser must be shown unless `expressions` is empty.
struct MockExpressionChooser {
    expressions: Rc<Vec<String>>,
    target: usize,
    replace_all: bool,
    method: usize,
    /// The first assertion of the mock that failed.
    error: Rc<RefCell<Option<String>>>,
    shown_target_chooser: Rc<Cell<bool>>,
}

impl MockExpressionChooser {
    fn from_options(options: &serde_json::Value) -> HookResult<MockExpressionChooser> {
        let expressions = options
            .get("expressions")
            .cloned()
            .ok_or_else(|| failed("no `expressions` option"))?;
        let expressions: Vec<String> = serde_json::from_value(expressions)
            .map_err(|error| failed(format!("malformed `expressions` option: {error}")))?;
        let target = options
            .get("target")
            .and_then(|it| it.as_u64())
            .ok_or_else(|| failed("no `target` option"))? as usize;
        let replace_all = options
            .get("replaceAll")
            .and_then(|it| it.as_bool())
            .unwrap_or(false);
        let method = options
            .get("method")
            .and_then(|it| it.as_u64())
            .unwrap_or(0) as usize;
        Ok(MockExpressionChooser {
            expressions: Rc::new(expressions),
            target,
            replace_all,
            method,
            error: Rc::default(),
            shown_target_chooser: Rc::default(),
        })
    }

    fn ui(&self) -> MockRefactoringUi {
        let expressions = self.expressions.clone();
        let target = self.target;
        let replace_all = self.replace_all;
        let method = self.method;
        let error = self.error.clone();
        let shown_target_chooser = self.shown_target_chooser.clone();
        MockRefactoringUi::new().with_responder(move |data| {
            let fail = |message: String| {
                error.borrow_mut().get_or_insert(message);
                None
            };
            let RefactoringPrepareData::ExpressionChooser(data) = data else {
                return fail(format!("unexpected `{}` refactoring step", data.kind_name()));
            };
            let selected = match data.step {
                ExpressionChooserStep::TargetExpression => {
                    shown_target_chooser.set(true);
                    let labels: Vec<&str> =
                        data.candidates.iter().map(|it| it.label.as_str()).collect();
                    if labels != *expressions {
                        return fail(format!(
                            "chooser expressions differ\nexpected: {expressions:?}\nactual:   {labels:?}"
                        ));
                    }
                    match data.candidates.get(target) {
                        Some(candidate) => candidate.id,
                        None => {
                            return fail(format!(
                                "no target expression #{target} among {labels:?}"
                            ));
                        }
                    }
                }
                ExpressionChooserStep::Occurrences => {
                    let index = usize::from(replace_all);
                    match data.candidates.get(index) {
                        Some(candidate) => candidate.id,
                        None => return fail("malformed occurrences chooser".to_owned()),
                    }
                }
                ExpressionChooserStep::EnclosingFunction => match data.candidates.get(method) {
                    Some(candidate) => candidate.id,
                    None => return fail(format!("no enclosing function #{method}")),
                },
                step => return fail(format!("unexpected expression chooser step {step:?}")),
            };
            Some(RefactoringUserInput::ExpressionChooser(
                ExpressionChooserInput { selected },
            ))
        })
    }

    fn check(&self) -> HookResult<()> {
        if let Some(error) = self.error.borrow().clone() {
            return Err(failed(error));
        }
        if !self.expressions.is_empty() && !self.shown_target_chooser.get() {
            return Err(failed("Chooser isn't shown"));
        }
        Ok(())
    }
}
