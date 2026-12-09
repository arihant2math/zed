//! The interactive refactorings, driven by the answers of the user to their steps.

use std::collections::VecDeque;

use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_ide::framework::refactoring::{
    RefactoringConflict, RefactoringContext, RefactoringHandler, RefactoringPrepareData,
    RefactoringUi, RefactoringUserInput,
};
use rover_ide::framework::{FilePosition, FileRange, find_element_at};
use rover_ide::refactoring::change_signature::RsChangeSignatureHandler;
use rover_ide::refactoring::extract_function::RsExtractFunctionHandler;
use rover_ide::refactoring::extract_struct_fields::RsExtractStructFieldsAction;
use rover_ide::refactoring::extract_trait::RsExtractTraitHandler;
use rover_ide::refactoring::generate::constructor::GenerateConstructorAction;
use rover_ide::refactoring::generate::getter::GenerateGetterAction;
use rover_ide::refactoring::generate::setter::GenerateSetterAction;
use rover_ide::refactoring::implement_members::ImplementMembersHandler;
use rover_ide::refactoring::inline_function::RsInlineFunctionHandler;
use rover_ide::refactoring::inline_type_alias::RsInlineTypeAliasHandler;
use rover_ide::refactoring::inline_value::RsInlineValueHandler;
use rover_ide::refactoring::introduce_constant::RsIntroduceConstantHandler;
use rover_ide::refactoring::introduce_parameter::RsIntroduceParameterHandler;
use rover_ide::refactoring::introduce_variable::RsIntroduceVariableHandler;
use rover_ide::refactoring::move_::{
    FileOrDirectory, RsMoveFilesOrDirectoriesHandler, RsMoveTopLevelItemsHandler,
};
use rover_syntax::generated::nodes::RsTypeAlias;
use rover_syntax::red::SyntaxToken;

use crate::engine::actions::editor_at;
use crate::engine::analysis::target_elements;
use crate::engine::guarded;
use crate::handlers::refactoring::title;
use crate::handlers::{RefactoringChange, RefactoringRun, RefactoringRunOutcome};
use crate::protocol::RefactoringKind;
use crate::sandbox::Sandbox;

/// Answers the steps of a refactoring with the inputs of the user so far, recording the first
/// step without an answer.
struct ReplayUi {
    answers: VecDeque<RefactoringUserInput>,
    pending: Option<RefactoringPrepareData>,
    ignore_conflicts: bool,
    conflicts: Vec<String>,
}

impl RefactoringUi for ReplayUi {
    fn request(&mut self, data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        if self.pending.is_some() {
            return None;
        }
        let answer = self.answers.pop_front();
        if answer.is_none() {
            self.pending = Some(data);
        }
        answer
    }

    fn confirm_conflicts(&mut self, conflicts: &[RefactoringConflict]) -> bool {
        if !self.ignore_conflicts {
            self.conflicts
                .extend(conflicts.iter().map(|conflict| conflict.message.clone()));
        }
        self.ignore_conflicts
    }
}

/// The token at the caret, or before it at the end of a token.
fn token_at_caret(ctx: &RefactoringContext<'_>) -> Option<SyntaxToken> {
    let root = ctx.file.syntax(ctx.db);
    let caret = ctx.editor.caret_offset();
    find_element_at(&root, caret)
        .or_else(|| find_element_at(&root, caret.checked_sub(TextSize::new(1))?))
}

fn invoke_handler(
    ctx: &mut RefactoringContext<'_>,
    kind: RefactoringKind,
    handler: &dyn RefactoringHandler,
) -> Result<(), String> {
    let not_available = || format!("{} is not available here", title(kind));
    let token = token_at_caret(ctx).ok_or_else(not_available)?;
    if !handler.is_available_on_element_in_editor_and_file(ctx.db, &token, ctx.editor, &ctx.file)
    {
        return Err(not_available());
    }
    handler.invoke(ctx);
    Ok(())
}

/// The "Inline" action: the first inline handler able to inline the element at the caret.
fn inline(ctx: &mut RefactoringContext<'_>) -> Result<(), String> {
    let db = ctx.db;
    if let Some(token) = token_at_caret(ctx)
        && RsInlineFunctionHandler
            .is_available_on_element_in_editor_and_file(db, &token, ctx.editor, &ctx.file)
    {
        RsInlineFunctionHandler.invoke(ctx);
        return Ok(());
    }
    let position = FilePosition {
        file_id: ctx.editor.file_id(),
        offset: ctx.editor.caret_offset(),
    };
    let target = target_elements(db, position)
        .into_iter()
        .next()
        .ok_or("Cannot perform refactoring. There is no element to inline")?;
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
    Err("Cannot perform refactoring. The element cannot be inlined".to_owned())
}

/// The "Move" action on the top level items at the caret.
fn move_items(ctx: &mut RefactoringContext<'_>) -> Result<(), String> {
    let token = token_at_caret(ctx).ok_or("Move is not available here")?;
    for node in token.parent_ancestors() {
        let element = PsiNode::new(RsNode::from(node));
        if RsMoveTopLevelItemsHandler.try_to_move(ctx, &element) {
            return Ok(());
        }
    }
    Err("Move is not available here".to_owned())
}

fn move_files(ctx: &mut RefactoringContext<'_>, paths: &[VfsPath]) -> Result<(), String> {
    let vfs = ctx.db.vfs();
    let elements: Vec<FileOrDirectory> = paths
        .iter()
        .map(|path| {
            let is_directory = vfs
                .file_id(path)
                .is_some_and(|file_id| vfs.is_directory(file_id));
            if is_directory {
                FileOrDirectory::Directory(path.clone())
            } else {
                FileOrDirectory::File(path.clone())
            }
        })
        .collect();
    if !RsMoveFilesOrDirectoriesHandler.can_move(ctx.db, &elements, None) {
        return Err("These files cannot be moved".to_owned());
    }
    RsMoveFilesOrDirectoriesHandler.do_move(ctx, &elements, None, None);
    Ok(())
}

fn invoke(
    ctx: &mut RefactoringContext<'_>,
    kind: RefactoringKind,
    files: &[VfsPath],
) -> Result<(), String> {
    match kind {
        RefactoringKind::ChangeSignature => invoke_handler(ctx, kind, &RsChangeSignatureHandler),
        RefactoringKind::ExtractFunction => invoke_handler(ctx, kind, &RsExtractFunctionHandler),
        RefactoringKind::Inline => inline(ctx),
        RefactoringKind::MoveItems => move_items(ctx),
        RefactoringKind::MoveFiles => move_files(ctx, files),
        RefactoringKind::ExtractTrait => invoke_handler(ctx, kind, &RsExtractTraitHandler),
        RefactoringKind::ExtractStructFields => {
            invoke_handler(ctx, kind, &RsExtractStructFieldsAction)
        }
        RefactoringKind::GenerateConstructor => {
            invoke_handler(ctx, kind, &GenerateConstructorAction)
        }
        RefactoringKind::GenerateGetter => {
            invoke_handler(ctx, kind, &GenerateGetterAction::default())
        }
        RefactoringKind::GenerateSetter => invoke_handler(ctx, kind, &GenerateSetterAction),
        RefactoringKind::ImplementMembers => invoke_handler(ctx, kind, &ImplementMembersHandler),
        RefactoringKind::IntroduceVariable => {
            invoke_handler(ctx, kind, &RsIntroduceVariableHandler)
        }
        RefactoringKind::IntroduceConstant => {
            invoke_handler(ctx, kind, &RsIntroduceConstantHandler)
        }
        RefactoringKind::IntroduceParameter => {
            invoke_handler(ctx, kind, &RsIntroduceParameterHandler)
        }
    }
}

fn run_in(db: &RoverDb, run: &RefactoringRun<'_>) -> RefactoringRunOutcome {
    let Some(file) = RsFileBase::from_file_id(db, run.selection.file_id) else {
        return RefactoringRunOutcome::NotApplicable("Not a Rust file".to_owned());
    };
    let Some(mut editor) = editor_at(db, run.selection) else {
        return RefactoringRunOutcome::NotApplicable("The file has no text".to_owned());
    };
    let files: Vec<VfsPath> = run
        .files
        .iter()
        .filter_map(|&file_id| db.file_path(file_id))
        .collect();
    let mut ui = ReplayUi {
        answers: run.answers.iter().cloned().collect(),
        pending: None,
        ignore_conflicts: run.ignore_conflicts,
        conflicts: Vec::new(),
    };
    let plan = {
        let mut ctx = RefactoringContext::new(db, &mut editor, file, &mut ui);
        if let Err(error) = invoke(&mut ctx, run.kind, &files) {
            return RefactoringRunOutcome::NotApplicable(error);
        }
        ctx.finish()
    };
    if let Some(step) = ui.pending {
        return RefactoringRunOutcome::NeedsInput(step);
    }
    if !ui.conflicts.is_empty() {
        return RefactoringRunOutcome::Conflicts(ui.conflicts);
    }
    if let Some(hint) = editor.error_hints().first() {
        return RefactoringRunOutcome::Failed(hint.text.clone());
    }
    let plan = match plan {
        Ok(plan) => plan,
        Err(error) => return RefactoringRunOutcome::Failed(error.to_string()),
    };
    let selection = plan.selection.or_else(|| {
        plan.caret.map(|caret| FileRange {
            file_id: caret.file_id,
            range: TextRange::empty(caret.offset),
        })
    });
    RefactoringRunOutcome::Done(RefactoringChange {
        edit: plan.edit,
        selection,
        linked_ranges: plan.linked_ranges,
    })
}

/// Runs the refactoring in the sandbox, whose changes are rolled back once it finishes.
pub fn run(sandbox: &Sandbox, run: &RefactoringRun<'_>) -> RefactoringRunOutcome {
    sandbox.run(|db| {
        guarded(title(run.kind), || run_in(db, run)).unwrap_or_else(|| {
            RefactoringRunOutcome::Failed(format!("{} failed", title(run.kind)))
        })
    })
}
