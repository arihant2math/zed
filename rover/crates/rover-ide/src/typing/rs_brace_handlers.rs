//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsBraceHandlers.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;

use crate::framework::editor::Editor;
use crate::typing::rs_enableable_backspace_handler_delegate::RsEnableableBackspaceHandlerDelegate;
use crate::typing::utils::{
    HighlighterIterator, TypedHandlerResult, UtilsDocumentExt, is_valid_offset,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BraceKind {
    pub char: char,
    pub token_type: SyntaxKind,
}

impl BraceKind {
    pub const fn new(char: char, token_type: SyntaxKind) -> BraceKind {
        BraceKind { char, token_type }
    }
}

/// Decides when a pair of braces the platform does not pair itself is completed and skipped.
pub trait BraceHandler {
    fn opening(&self) -> BraceKind;

    fn closing(&self) -> BraceKind;

    /// Whether typing the opening brace at the caret of `editor` also inserts the closing one.
    fn should_complete(&self, editor: &Editor) -> bool;

    /// The number of unclosed opening braces around the caret of `editor`.
    fn calculate_balance(&self, editor: &Editor) -> i32;
}

/// Completes the closing brace of `H` when the opening one is typed and steps over an existing
/// closing brace when it is typed.
#[derive(Debug, Clone)]
pub struct RsBraceTypedHandler<H> {
    handler: H,
    opening_typed: bool,
    /// IntelliJ's `CodeInsightSettings.AUTOINSERT_PAIR_BRACKET`.
    pub autoinsert_pair_bracket: bool,
}

impl<H: BraceHandler> RsBraceTypedHandler<H> {
    pub fn new(handler: H) -> RsBraceTypedHandler<H> {
        RsBraceTypedHandler {
            handler,
            opening_typed: false,
            autoinsert_pair_bracket: true,
        }
    }

    pub fn handler(&self) -> &H {
        &self.handler
    }

    /// Called before `c` is inserted at the caret of `editor`.
    pub fn before_char_typed(
        &mut self,
        db: &RoverDb,
        c: char,
        editor: &mut Editor,
    ) -> TypedHandlerResult {
        if RsFile::from_file_id(db, editor.file_id()).is_none() {
            return TypedHandlerResult::Continue;
        }

        if self.autoinsert_pair_bracket {
            let opening = self.handler.opening();
            let closing = self.handler.closing();
            if c == opening.char {
                self.opening_typed = self.handler.should_complete(editor);
            } else if c == closing.char {
                let Some(lexer) = editor.create_lexer(editor.caret_offset()) else {
                    return TypedHandlerResult::Continue;
                };
                let token_kind = lexer.syntax_kind();
                if token_kind == Some(closing.token_type)
                    && self.handler.calculate_balance(editor) == 0
                {
                    editor.move_caret_relatively(1);
                    return TypedHandlerResult::Stop;
                }
            }
        }

        TypedHandlerResult::Continue
    }

    /// Called after `c` was inserted at the caret of `editor`.
    pub fn char_typed(
        &mut self,
        db: &RoverDb,
        _c: char,
        editor: &mut Editor,
    ) -> TypedHandlerResult {
        if RsFile::from_file_id(db, editor.file_id()).is_none() {
            return TypedHandlerResult::Continue;
        }

        if self.opening_typed {
            self.opening_typed = false;
            let balance = self.handler.calculate_balance(editor);
            if balance == 1 {
                let offset = editor.caret_offset();
                let mut closing = [0; 4];
                let closing = self.handler.closing().char.encode_utf8(&mut closing);
                if let Err(error) = editor.insert_string(offset, closing) {
                    tracing::error!("cannot insert the closing brace: {error}");
                }
            }
        }

        TypedHandlerResult::Continue
    }
}

impl<H: BraceHandler + Default> Default for RsBraceTypedHandler<H> {
    fn default() -> RsBraceTypedHandler<H> {
        RsBraceTypedHandler::new(H::default())
    }
}

/// Deletes the closing brace of `H` together with an opening brace it pairs with.
#[derive(Debug, Clone)]
pub struct RsBraceBackspaceHandler<H> {
    handler: H,
    enabled: bool,
}

impl<H: BraceHandler> RsBraceBackspaceHandler<H> {
    pub fn new(handler: H) -> RsBraceBackspaceHandler<H> {
        RsBraceBackspaceHandler {
            handler,
            enabled: false,
        }
    }

    pub fn handler(&self) -> &H {
        &self.handler
    }
}

impl<H: BraceHandler + Default> Default for RsBraceBackspaceHandler<H> {
    fn default() -> RsBraceBackspaceHandler<H> {
        RsBraceBackspaceHandler::new(H::default())
    }
}

impl<H: BraceHandler> RsEnableableBackspaceHandlerDelegate for RsBraceBackspaceHandler<H> {
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn deleting(&mut self, db: &RoverDb, c: char, editor: &mut Editor) -> bool {
        if c == self.handler.opening().char && RsFile::from_file_id(db, editor.file_id()).is_some()
        {
            let iterator = HighlighterIterator::new(editor.text(), editor.caret_offset());
            return iterator.syntax_kind() == Some(self.handler.closing().token_type);
        }
        false
    }

    fn deleted(&mut self, _db: &RoverDb, _c: char, editor: &mut Editor) -> bool {
        let balance = self.handler.calculate_balance(editor);
        if balance < 0
            && let Err(error) = editor.delete_char(editor.caret_offset())
        {
            tracing::error!("cannot delete the closing brace: {error}");
        }
        true
    }
}

pub trait RsBraceHandlersExt {
    /// A highlighter iterator at `offset`, `None` if the offset is out of the document or there
    /// is no token at it.
    fn create_lexer(&self, offset: TextSize) -> Option<HighlighterIterator<'_>>;
}

impl RsBraceHandlersExt for Editor {
    fn create_lexer(&self, offset: TextSize) -> Option<HighlighterIterator<'_>> {
        if !is_valid_offset(i64::from(offset.raw()), self.text()) {
            return None;
        }
        let lexer = HighlighterIterator::new(self.text(), offset);
        (!lexer.at_end()).then_some(lexer)
    }
}
