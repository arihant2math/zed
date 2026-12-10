//! Basic completion and lookup item selection, what `CodeCompletionHandlerBase` does: the
//! contributors run on a copy of the file (or of the code fragment) with the dummy
//! identifier inserted at the caret.

use std::sync::{Arc, LazyLock};

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::completion_utils::{OriginalFile, set_original_file};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::completion::ALL_COMPLETION_PROVIDERS;
use rover_ide::completion::rs_completion_confidence::RsCompletionConfidence;
use rover_ide::console::{RsConsoleCodeFragmentContext, RsConsoleOneCommandContext};
use rover_ide::framework::{
    AUTO_INSERT_SELECT_CHAR, CompletionContributor, CompletionInitializationContext,
    CompletionParameters, CompletionResult, CompletionType, Editor, collect_completions,
    find_element_at, find_prefix, insert_lookup_element,
};
use rover_ide::typing::{AutoPopupRequest, RsTypedHandler, TypedHandlerResult};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::STRING_LITERAL_ELEMENTS;
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::toml_syntax::parse_toml_file;
use rover_test_harness::hooks::{CompletionOutcome, CompletionVariant, HookError, HookResult};
use rover_toml::completion::cargo_toml_completion_contributor::CargoTomlCompletionContributor;
use rover_toml::completion::rs_cargo_toml_integration_completion_contributor::RsCargoTomlIntegrationCompletionContributor;

static TOML_CONTRIBUTORS: LazyLock<Vec<Arc<dyn CompletionContributor>>> =
    LazyLock::new(|| vec![Arc::new(CargoTomlCompletionContributor::new())]);

/// The contributors of Rust files: Rust's own, then the one of the TOML plugin.
static RUST_CONTRIBUTORS: LazyLock<Vec<Arc<dyn CompletionContributor>>> = LazyLock::new(|| {
    let mut contributors = ALL_COMPLETION_PROVIDERS.clone();
    contributors.push(Arc::new(RsCargoTomlIntegrationCompletionContributor::new()));
    contributors
});

struct Completion {
    results: Vec<CompletionResult>,
    offset: TextSize,
}

/// The text completion runs in: the file of the editor, or the input of a Rust console.
#[derive(Clone, Copy)]
enum Target<'a> {
    File,
    /// The editor holds the input of a console that executed these commands.
    Console(&'a [String]),
    /// The editor holds a code fragment made by the Kotlin constructor `constructor` in the
    /// context of the element at `offset` of `file`.
    CodeFragment {
        file: FileId,
        offset: TextSize,
        constructor: &'a str,
    },
}

/// The `RsReplCodeFragment` of the console input `text` after `previous_commands`, set up the
/// way `RsConsoleCompletionTestFixture.prepare` does.
fn console_fragment(
    db: &RoverDb,
    text: &str,
    previous_commands: &[String],
) -> HookResult<RsCodeFragment> {
    let initial_context = RsConsoleCodeFragmentContext::create_context(db, None, &[String::new()]);
    let initial_context = AnyRsElement::from_psi_node(initial_context.psi())
        .ok_or_else(|| HookError::Failed("the console context is not a Rust element".to_owned()))?;
    let fragment = RsCodeFragment::new_repl(text, initial_context.clone());
    let mut context = RsConsoleCodeFragmentContext::new(db, Some(&fragment));
    for command in previous_commands {
        let command = RsCodeFragment::new_repl(command, initial_context.clone());
        context.add_to_context(&RsConsoleOneCommandContext::new(db, &command));
    }
    context.update_context(db, &fragment);
    if fragment.crate_root(db).is_none() {
        return Err(HookError::Failed(
            "the console code fragment has no crate root".to_owned(),
        ));
    }
    Ok(fragment)
}

fn run_completion(
    db: &RoverDb,
    editor: &mut Editor,
    invocation_count: u32,
) -> HookResult<Completion> {
    run_completion_in(db, editor, invocation_count, Target::File)
}

fn run_completion_in(
    db: &RoverDb,
    editor: &mut Editor,
    invocation_count: u32,
    target: Target<'_>,
) -> HookResult<Completion> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let file_id = editor.file_id();
    let fragment = match target {
        Target::File => None,
        Target::Console(previous_commands) => {
            Some(console_fragment(db, editor.text(), previous_commands)?)
        }
        Target::CodeFragment {
            file,
            offset,
            constructor,
        } => Some(super::highlight::code_fragment(
            db,
            file,
            offset,
            constructor,
            editor.text(),
        )?),
    };
    let is_toml = fragment.is_none()
        && db
            .file_path(file_id)
            .is_some_and(|path| path.extension() == Some("toml"));
    let contributors: &[Arc<dyn CompletionContributor>] = if is_toml {
        &TOML_CONTRIBUTORS
    } else {
        &RUST_CONTRIBUTORS
    };
    let original: SyntaxNode = if let Some(fragment) = &fragment {
        Some(fragment.root().clone())
    } else if is_toml {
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
    let copy: SyntaxNode = if let Some(fragment) = &fragment {
        fragment
            .copy_with_edit(edit)
            .ok_or_else(|| HookError::Failed("cannot copy the code fragment".to_owned()))?
            .root()
            .clone()
    } else if is_toml {
        let copied = edit
            .try_apply(&text)
            .map_err(|error| HookError::Failed(format!("cannot copy the file: {error}")))?;
        let copy = parse_toml_file(&copied, file_id).syntax().clone();
        set_original_file(
            &copy,
            OriginalFile {
                root: PsiNode::new(RsNode::from(original.clone())),
                edit,
            },
        );
        copy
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
        out_of_scope_items_limit: None,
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

/// `CompletionAutoPopupHandler` with `CompletionAutoPopupTester.typeWithPauses`: before each
/// char is typed, `RsTypedHandler.checkAutoPopup` may request an auto popup whose condition is
/// checked once the char is committed, and unless it stops the other delegates, a letter, digit
/// or `_` requests one unconditionally. A requested popup shows the variants of a basic
/// completion with no explicit invocation, unless a `CompletionConfidence` skips it at the
/// element before the caret (the language's, then the platform's `SkipAutopopupInStrings`); a
/// shown lookup stays open while identifier chars are typed and has items.
pub fn type_with_auto_popup(db: &RoverDb, editor: &mut Editor, text: &str) -> HookResult<bool> {
    let mut lookup_shown = false;
    for c in text.chars() {
        let identifier_char = c.is_alphanumeric() || c == '_';
        let (result, request) = RsTypedHandler.check_auto_popup(db, c, editor);
        super::typing::type_text(db, editor, c.encode_utf8(&mut [0; 4]))?;
        if lookup_shown && identifier_char {
            lookup_shown = !run_completion(db, editor, 0)?.results.is_empty();
            continue;
        }
        let requested = match request {
            Some(AutoPopupRequest::Completion(condition)) => {
                RsFile::from_file_id(db, editor.file_id()).is_some_and(|file| condition(db, &file))
            }
            Some(AutoPopupRequest::ParameterInfo) | None => false,
        };
        let scheduled = requested || (result == TypedHandlerResult::Continue && identifier_char);
        lookup_shown = scheduled
            && !should_skip_autopopup(db, editor)
            && !run_completion(db, editor, 0)?.results.is_empty();
    }
    Ok(lookup_shown)
}

fn should_skip_autopopup(db: &RoverDb, editor: &Editor) -> bool {
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return false;
    };
    let offset = editor.caret_offset();
    let Some(element) = find_element_at(
        &root,
        offset.checked_sub(TextSize::new(1)).unwrap_or_default(),
    ) else {
        return false;
    };
    if let Some(skip) = RsCompletionConfidence.should_skip_autopopup(db, &element, offset) {
        return skip;
    }
    STRING_LITERAL_ELEMENTS.contains(element.kind())
}

pub fn complete(
    db: &RoverDb,
    editor: &mut Editor,
    invocation_count: u32,
    auto_insert_single: bool,
) -> HookResult<CompletionOutcome> {
    complete_in(
        db,
        editor,
        invocation_count,
        auto_insert_single,
        Target::File,
    )
}

/// [`complete`] in the input of a Rust console that executed `previous_commands`.
pub fn complete_in_console(
    db: &RoverDb,
    editor: &mut Editor,
    previous_commands: &[String],
    invocation_count: u32,
    auto_insert_single: bool,
) -> HookResult<CompletionOutcome> {
    complete_in(
        db,
        editor,
        invocation_count,
        auto_insert_single,
        Target::Console(previous_commands),
    )
}

/// [`complete`] in a code fragment made by the Kotlin constructor `constructor` in the
/// context of the element at `offset` of `file`.
pub fn complete_in_code_fragment(
    db: &RoverDb,
    editor: &mut Editor,
    file: FileId,
    offset: TextSize,
    constructor: &str,
    invocation_count: u32,
    auto_insert_single: bool,
) -> HookResult<CompletionOutcome> {
    complete_in(
        db,
        editor,
        invocation_count,
        auto_insert_single,
        Target::CodeFragment {
            file,
            offset,
            constructor,
        },
    )
}

fn complete_in(
    db: &RoverDb,
    editor: &mut Editor,
    invocation_count: u32,
    auto_insert_single: bool,
    target: Target<'_>,
) -> HookResult<CompletionOutcome> {
    let completion = run_completion_in(db, editor, invocation_count, target)?;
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
                psi_element: it
                    .element
                    .psi_element()
                    .and_then(|key| SyntaxKind::from_raw(key.ptr.kind())),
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
    select_completion_in(db, editor, lookup_string, completion_char, Target::File)
}

/// [`select_completion`] in the input of a Rust console that executed `previous_commands`.
pub fn select_completion_in_console(
    db: &RoverDb,
    editor: &mut Editor,
    previous_commands: &[String],
    lookup_string: &str,
    completion_char: char,
) -> HookResult<()> {
    select_completion_in(
        db,
        editor,
        lookup_string,
        completion_char,
        Target::Console(previous_commands),
    )
}

fn select_completion_in(
    db: &RoverDb,
    editor: &mut Editor,
    lookup_string: &str,
    completion_char: char,
    target: Target<'_>,
) -> HookResult<()> {
    let completion = run_completion_in(db, editor, 1, target)?;
    let index = completion
        .results
        .iter()
        .position(|it| it.element.lookup_string() == lookup_string)
        .ok_or_else(|| HookError::Failed(format!("no lookup item `{lookup_string}`")))?;
    insert(db, editor, &completion, index, completion_char)
}
