//! Quick fixes and intentions, replacing IntelliJ's `LocalQuickFix`, `IntentionAction` and
//! `BaseElementAtCaretIntentionAction`.

use std::any::Any;
use std::fmt;

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::injected::InjectedFile;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError, WorkspaceEdit};
use rover_syntax::doc_syntax::RsDocCommentElementType;
use rover_syntax::red::{SyntaxNode, SyntaxToken, TokenAtOffset};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{TextEdit, TextEditError};

use crate::framework::editor::Editor;
use crate::framework::refactoring::RefactoringUi;

/// Everything an action needs to modify code: the database, the editor it was invoked in (if
/// any), the transaction accumulating its edits and the UI to ask the user for input.
pub struct ActionContext<'a> {
    pub db: &'a RoverDb,
    pub editor: Option<&'a mut Editor>,
    pub ui: Option<&'a mut dyn RefactoringUi>,
    pub transaction: PsiTransaction,
}

impl<'a> ActionContext<'a> {
    pub fn new(db: &'a RoverDb) -> ActionContext<'a> {
        ActionContext {
            db,
            editor: None,
            ui: None,
            transaction: PsiTransaction::new(),
        }
    }

    pub fn with_editor(mut self, editor: &'a mut Editor) -> ActionContext<'a> {
        self.editor = Some(editor);
        self
    }

    pub fn with_ui(mut self, ui: &'a mut dyn RefactoringUi) -> ActionContext<'a> {
        self.ui = Some(ui);
        self
    }

    pub fn editor(&mut self) -> Option<&mut Editor> {
        self.editor.as_deref_mut()
    }

    /// Adds the edit built by `editor` to the transaction.
    pub fn add_syntax_edit(&mut self, editor: SyntaxEditor) -> Result<(), PsiTransactionError> {
        let FileSyntaxEdit { file_id, edit, .. } = file_syntax_edit(self.db, editor)?;
        self.transaction.add_file_edit(file_id, edit)?;
        Ok(())
    }

    /// Applies all pending modifications to the database, IntelliJ's
    /// `PsiDocumentManager.commitAllDocuments` followed by `doPostponedOperationsAndUnblockDocument`:
    /// typing done through the editor first, then the edits of the transaction. Afterwards the
    /// editor shows the committed text, with its caret and markers moved accordingly.
    pub fn commit(&mut self) -> Result<(), PsiTransactionError> {
        flush_and_commit(self.db, self.editor.as_deref_mut(), &mut self.transaction)
    }

    /// All modifications of the action relative to the texts it started with.
    pub fn finish(mut self) -> Result<WorkspaceEdit, TextEditError> {
        self.flush_editor()?;
        Ok(self.transaction.into_workspace_edit())
    }

    fn flush_editor(&mut self) -> Result<(), TextEditError> {
        if let Some(editor) = self.editor.as_deref_mut()
            && editor.document().is_modified()
        {
            let file_id = editor.file_id();
            let edit = editor.take_pending_edit();
            self.transaction.add_file_edit(file_id, edit)?;
        }
        Ok(())
    }
}

/// The edit of a file built by a [`SyntaxEditor`].
pub struct FileSyntaxEdit {
    pub file_id: FileId,
    pub edit: TextEdit,
    /// Whether the editor modified a file injected into `file_id`.
    pub is_injected: bool,
}

/// The edit of the file whose tree `editor` modifies. The modifications of a file injected into
/// a host element are made to the host, as IntelliJ commits the changes of injected PSI.
pub fn file_syntax_edit(
    db: &RoverDb,
    editor: SyntaxEditor,
) -> Result<FileSyntaxEdit, PsiTransactionError> {
    let root = editor.root().clone();
    if let Some(file_id) = root.file_id() {
        let edit = editor.finish()?.text_edit;
        return Ok(FileSyntaxEdit {
            file_id,
            edit,
            is_injected: false,
        });
    }
    let injected = InjectedFile::of_root(&root).ok_or(PsiTransactionError::DetachedTree)?;
    let file_id = injected
        .host_file()
        .ok_or(PsiTransactionError::DetachedTree)?;
    let edit = editor.finish()?.text_edit;
    let edit = injected
        .host_edit(db, &edit)
        .ok_or(PsiTransactionError::DetachedTree)?;
    Ok(FileSyntaxEdit {
        file_id,
        edit,
        is_injected: true,
    })
}

pub(crate) fn flush_and_commit(
    db: &RoverDb,
    editor: Option<&mut Editor>,
    transaction: &mut PsiTransaction,
) -> Result<(), PsiTransactionError> {
    let Some(editor) = editor else {
        transaction.commit_to_db(db)?;
        return Ok(());
    };
    let edit = if editor.document().is_modified() {
        transaction.add_file_edit(editor.file_id(), editor.take_pending_edit())?;
        None
    } else if db
        .file_text(editor.file_id())
        .is_none_or(|text| *text == *editor.text())
    {
        transaction.pending_text_edit(editor.file_id()).cloned()
    } else {
        // Edits were committed to the file since the editor was last synchronized.
        transaction.text_edit(editor.file_id())
    };
    let moved_to = db
        .vfs()
        .path(editor.file_id())
        .and_then(|path| transaction.pending_move_target(&path));
    transaction.commit_to_db(db)?;
    if let Some(file_id) = moved_to.and_then(|path| db.vfs().file_id(&path)) {
        editor.follow_moved_file(file_id);
    }
    editor.sync_with_db_after_edit(db, edit.as_ref());
    Ok(())
}

/// A fix of a problem reported by an annotator or an inspection, IntelliJ's `LocalQuickFix`.
/// The fix knows the elements it changes; [`LocalQuickFix::apply`] performs the change.
pub trait LocalQuickFix: Send + Sync {
    /// The text shown in the list of available fixes.
    fn name(&self) -> String {
        self.family_name()
    }

    /// The name of the group of similar fixes, used to apply all of them at once.
    fn family_name(&self) -> String;

    fn apply(&self, ctx: &mut ActionContext<'_>);

    fn starts_in_write_action(&self) -> bool {
        true
    }

    fn available_in_batch_mode(&self) -> bool {
        true
    }

    /// Whether the fix can be applied to an element expanded from a macro by modifying the macro
    /// call, as IntelliJ-Rust's `RsQuickFixBase` can.
    fn supports_macros(&self) -> bool {
        false
    }
}

impl fmt::Debug for dyn LocalQuickFix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("LocalQuickFix").field(&self.name()).finish()
    }
}

/// The context an intention collected to apply itself, with the text the intention is shown
/// with in this context.
pub struct IntentionContext {
    text: String,
    value: Box<dyn Any>,
}

impl IntentionContext {
    pub fn new<T: 'static>(text: impl Into<String>, value: T) -> IntentionContext {
        IntentionContext {
            text: text.into(),
            value: Box::new(value),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn downcast<T: 'static>(self) -> Option<T> {
        self.value.downcast().ok().map(|value| *value)
    }
}

impl fmt::Debug for IntentionContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IntentionContext")
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

/// An action available at the caret via the light bulb, IntelliJ's `IntentionAction`
/// specialized to `BaseElementAtCaretIntentionAction`.
pub trait IntentionAction: Send + Sync {
    fn text(&self) -> String;

    fn family_name(&self) -> String;

    /// Whether the intention applies to `element`, a leaf at the caret, and what it needs to
    /// apply itself.
    fn find_applicable_ctx(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<IntentionContext>;

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: IntentionContext);

    fn starts_in_write_action(&self) -> bool {
        true
    }

    /// The name of the intention type, e.g. `AddCurlyBracesIntention`, identifying it in tests.
    fn class_name(&self) -> &'static str {
        short_type_name(std::any::type_name::<Self>())
    }
}

/// The last path segment of a type name without generic arguments.
pub fn short_type_name(type_name: &'static str) -> &'static str {
    let name = type_name.split('<').next().unwrap_or(type_name);
    name.rsplit("::").next().unwrap_or(name)
}

/// How an intention treats a caret inside a macro call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvokeInside {
    /// The intention sees the element of the macro call under the caret.
    MacroCall,
    /// The intention sees the element of the macro expansion the caret maps to.
    MacroExpansion,
}

/// An intention with a typed context, IntelliJ-Rust's `RsElementBaseIntentionAction<Ctx>`.
///
/// [`RsElementBaseIntentionAction::find_applicable_context`] decides whether the intention is
/// available at the caret and collects everything needed to apply it into `Ctx`, which is passed
/// to [`RsElementBaseIntentionAction::invoke`]. `invoke` should be infallible: anything that may
/// be missing is checked when the context is collected.
pub trait RsElementBaseIntentionAction: Send + Sync {
    type Ctx: 'static;

    fn text(&self) -> String;

    fn family_name(&self) -> String;

    /// The text of the intention in a context; intentions whose text depends on the code they
    /// apply to override it.
    fn text_for(&self, _ctx: &Self::Ctx) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Self::Ctx>;

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Self::Ctx);

    /// How the intention behaves inside an attribute macro call. Choose
    /// [`InvokeInside::MacroCall`] if the intention is syntax-based and does not involve name
    /// resolution or type inference, or if it handles macros by itself.
    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroExpansion
    }

    /// How the intention behaves inside a function-like macro call. Choose
    /// [`InvokeInside::MacroCall`] if the intention is text-based and does not need a rich
    /// syntax structure, or if it handles macros by itself.
    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroExpansion
    }

    fn starts_in_write_action(&self) -> bool {
        true
    }
}

impl<T: RsElementBaseIntentionAction> IntentionAction for T {
    fn text(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::family_name(self)
    }

    fn find_applicable_ctx(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<IntentionContext> {
        let ctx = self.find_applicable_context(db, editor, element)?;
        Some(IntentionContext::new(self.text_for(&ctx), ctx))
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: IntentionContext) {
        match applicable.downcast::<T::Ctx>() {
            Some(applicable) => RsElementBaseIntentionAction::invoke(self, ctx, applicable),
            None => tracing::error!(
                "intention `{}` invoked with a foreign context",
                RsElementBaseIntentionAction::family_name(self)
            ),
        }
    }

    fn starts_in_write_action(&self) -> bool {
        RsElementBaseIntentionAction::starts_in_write_action(self)
    }
}

/// The leaf containing `offset`, IntelliJ's `PsiFile.findElementAt`. Doc comments are
/// descended into, so the leaf may belong to the Markdown tree of a doc comment.
pub fn find_element_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let token = match root.token_at_offset(offset) {
        TokenAtOffset::None => None,
        TokenAtOffset::Single(token) => token.text_range().contains(offset).then_some(token),
        TokenAtOffset::Between(_, right) => Some(right),
    }?;
    match RsDocCommentElementType::contents(&token) {
        Some(contents) => find_element_at(&contents, offset),
        None => Some(token),
    }
}

/// Finds where `intention` applies at the caret of `editor` in the file `root`: the leaf to the
/// right of the caret is tried first, then the one to the left, as in IntelliJ's
/// `BaseElementAtCaretIntentionAction`.
pub fn find_applicable_intention(
    db: &RoverDb,
    editor: &Editor,
    root: &SyntaxNode,
    intention: &dyn IntentionAction,
) -> Option<IntentionContext> {
    let offset = editor.caret_offset();
    if let Some(right) = find_element_at(root, offset)
        && let Some(ctx) = intention.find_applicable_ctx(db, editor, &right)
    {
        return Some(ctx);
    }
    let left = find_element_at(root, offset.checked_sub(TextSize::new(1))?)?;
    intention.find_applicable_ctx(db, editor, &left)
}
