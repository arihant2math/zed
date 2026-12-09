//! Basic completion and lookup item selection, what `CodeCompletionHandlerBase` does: the
//! contributors run on a copy of the file with the dummy identifier inserted at the caret.

use std::sync::{Arc, LazyLock};

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::completion::ALL_COMPLETION_PROVIDERS;
use rover_ide::framework::{
    AUTO_INSERT_SELECT_CHAR, CompletionContributor, CompletionInitializationContext,
    CompletionParameters, CompletionResult, CompletionType, Editor, collect_completions,
    find_element_at, find_prefix, insert_lookup_element,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::toml_syntax::parse_toml_file;
use rover_test_harness::hooks::{CompletionOutcome, CompletionVariant, HookError, HookResult};
use rover_toml::completion::cargo_toml_completion_contributor::CargoTomlCompletionContributor;

static TOML_CONTRIBUTORS: LazyLock<Vec<Arc<dyn CompletionContributor>>> =
    LazyLock::new(|| vec![Arc::new(CargoTomlCompletionContributor::new())]);

struct Completion {
    results: Vec<CompletionResult>,
    offset: TextSize,
}

fn run_completion(
    db: &RoverDb,
    editor: &mut Editor,
    invocation_count: u32,
) -> HookResult<Completion> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let file_id = editor.file_id();
    let is_toml = db
        .file_path(file_id)
        .is_some_and(|path| path.extension() == Some("toml"));
    let contributors: &[Arc<dyn CompletionContributor>] = if is_toml {
        &TOML_CONTRIBUTORS
    } else {
        &ALL_COMPLETION_PROVIDERS
    };
    let original: SyntaxNode = if is_toml {
        db.parse_toml_file(file_id).map(|it| it.syntax().clone())
    } else {
        db.rust_syntax(file_id)
    }
    .ok_or_else(|| HookError::Failed("the file has no syntax tree".to_owned()))?;
    let text = editor.text().to_owned();
    let caret = editor.caret_offset();
    let mut context = CompletionInitializationContext::new(
        original.clone(),
        &text,
        caret,
        CompletionType::Basic,
        invocation_count,
    );
    if let Some(selection) = editor.selection_range() {
        context.start_offset = selection.start();
        context.selection_end_offset = selection.end();
    }
    for contributor in contributors {
        contributor.before_completion(&mut context);
    }
    let edit = TextEdit::replace(
        TextRange::new(context.start_offset, context.selection_end_offset),
        context.dummy_identifier.clone(),
    );
    let copy: SyntaxNode = if is_toml {
        let copied = edit
            .try_apply(&text)
            .map_err(|error| HookError::Failed(format!("cannot copy the file: {error}")))?;
        parse_toml_file(&copied, file_id).syntax().clone()
    } else {
        let file = RsFile::from_file_id(db, file_id)
            .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
        file.copy_with_edit(db, edit)
            .ok_or_else(|| HookError::Failed("cannot copy the file".to_owned()))?
            .syntax_node(db)
            .syntax()
            .clone()
    };
    let offset = context.start_offset;
    let position = find_element_at(&copy, offset)
        .ok_or_else(|| HookError::Failed("no element at the caret".to_owned()))?;
    let parameters = CompletionParameters {
        position: position.clone(),
        original_file: original,
        offset,
        completion_type: CompletionType::Basic,
        invocation_count,
    };
    let prefix = find_prefix(&position, offset);
    let contributors: Vec<&dyn CompletionContributor> =
        contributors.iter().map(|it| &**it).collect();
    let results = collect_completions(db, &contributors, &parameters, &prefix);
    Ok(Completion { results, offset })
}

fn insert(
    db: &RoverDb,
    editor: &mut Editor,
    completion: &Completion,
    index: usize,
    completion_char: char,
) -> HookResult<()> {
    let result = &completion.results[index];
    let prefix_start = completion.offset - TextSize::of(result.matcher.prefix());
    insert_lookup_element(db, editor, &result.element, prefix_start, completion_char)
        .map_err(|error| HookError::Failed(format!("cannot insert the item: {error}")))?;
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    Ok(())
}

pub fn complete(
    db: &RoverDb,
    editor: &mut Editor,
    invocation_count: u32,
    auto_insert_single: bool,
) -> HookResult<CompletionOutcome> {
    let completion = run_completion(db, editor, invocation_count)?;
    if auto_insert_single && completion.results.len() == 1 {
        insert(db, editor, &completion, 0, AUTO_INSERT_SELECT_CHAR)?;
        return Ok(CompletionOutcome::Inserted);
    }
    Ok(CompletionOutcome::Lookup(
        completion
            .results
            .iter()
            .map(|it| CompletionVariant {
                lookup_string: it.element.lookup_string().to_owned(),
                presentable_text: it.element.presentable_text().to_owned(),
                tail_text: it.element.tail_text().map(str::to_owned),
                type_text: it.element.type_text().map(str::to_owned),
            })
            .collect(),
    ))
}

pub fn select_completion(
    db: &RoverDb,
    editor: &mut Editor,
    lookup_string: &str,
    completion_char: char,
) -> HookResult<()> {
    let completion = run_completion(db, editor, 1)?;
    let index = completion
        .results
        .iter()
        .position(|it| it.element.lookup_string() == lookup_string)
        .ok_or_else(|| HookError::Failed(format!("no lookup item `{lookup_string}`")))?;
    insert(db, editor, &completion, index, completion_char)
}
