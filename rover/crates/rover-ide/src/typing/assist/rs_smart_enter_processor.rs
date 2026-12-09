//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/RsSmartEnterProcessor.kt

use std::cell::Cell;
use std::iter;

use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsConstant, RsExternCrateItem, RsFunction, RsMatchArm, RsStructItem, RsTraitAlias,
    RsTypeAlias,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEditError;
use rover_base::text::TextSize;

use crate::framework::editor::Editor;
use crate::typing::assist::{
    AfterFunctionOrStructEnterProcessor, AfterSemicolonEnterProcessor, CommaFixer,
    FunctionOrStructFixer, MethodCallFixer, SemicolonFixer,
};

/// A fix of the code at the caret that `P` applies one element after another until the code is
/// complete, IntelliJ's `SmartEnterProcessorWithFixers.Fixer`.
pub trait Fixer<P> {
    fn apply(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        processor: &P,
        element: &SyntaxElement,
    ) -> Result<(), TextEditError>;
}

/// A step that moves the caret to its final position once the fixers are done, IntelliJ's
/// `SmartEnterProcessorWithFixers.FixEnterProcessor`.
pub trait FixEnterProcessor {
    /// Returns `true` if the processor handled the Enter, ending the chain.
    fn do_enter(
        &self,
        db: &RoverDb,
        at_caret: &SyntaxElement,
        file: &RsFile,
        editor: &mut Editor,
        modified: bool,
    ) -> bool;

    fn plain_enter(&self, db: &RoverDb, editor: &mut Editor) {
        plain_enter(db, editor)
    }
}

/// Starts a new line at the caret, IntelliJ's `IdeActions.ACTION_EDITOR_START_NEW_LINE`.
pub fn plain_enter(db: &RoverDb, editor: &mut Editor) {
    todo!()
}

/// Completes the statement at the caret and moves to a new line, IntelliJ's smart enter.
pub struct RsSmartEnterProcessor {
    fixers: Vec<Box<dyn Fixer<RsSmartEnterProcessor>>>,
    enter_processors: Vec<Box<dyn FixEnterProcessor>>,
    after_enter_processors: Vec<Box<dyn FixEnterProcessor>>,
    first_error_offset: Cell<Option<TextSize>>,
    attempt: u32,
}

impl Default for RsSmartEnterProcessor {
    fn default() -> RsSmartEnterProcessor {
        RsSmartEnterProcessor::new()
    }
}

impl RsSmartEnterProcessor {
    pub const MAX_ATTEMPTS: u32 = 20;

    pub fn new() -> RsSmartEnterProcessor {
        RsSmartEnterProcessor {
            fixers: vec![
                Box::new(MethodCallFixer),
                Box::new(SemicolonFixer),
                Box::new(CommaFixer),
                Box::new(FunctionOrStructFixer),
            ],
            enter_processors: vec![
                Box::new(AfterSemicolonEnterProcessor),
                Box::new(AfterFunctionOrStructEnterProcessor),
                Box::new(PlainEnterProcessor),
            ],
            after_enter_processors: Vec::new(),
            first_error_offset: Cell::new(None),
            attempt: 0,
        }
    }

    /// Completes the statement at the caret of `editor` and moves the caret. Returns `true` as
    /// the platform does, also if the processor gave up and restored the text.
    pub fn process(&mut self, db: &RoverDb, editor: &mut Editor, file: &RsFile) -> bool {
        todo!()
    }

    pub fn process_after_completion(
        &mut self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFile,
    ) -> bool {
        todo!()
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// The offset of the first error a fixer registered, where the caret is placed instead of
    /// at the end of the statement.
    pub fn first_error_offset(&self) -> Option<TextSize> {
        self.first_error_offset.get()
    }

    pub fn register_unresolved_error(&self, offset: TextSize) {
        if self.first_error_offset.get().is_none_or(|first| first > offset) {
            self.first_error_offset.set(Some(offset));
        }
    }

    pub fn get_statement_at_caret(
        &self,
        db: &RoverDb,
        editor: &Editor,
        file: &RsFile,
    ) -> Option<SyntaxElement> {
        let at_caret = statement_at_caret(db, editor, file)?;
        if at_caret.kind() == RawSyntaxKind::from(SyntaxKind::WHITE_SPACE) {
            return None;
        }
        let ancestors = iter::successors(Some(at_caret), |element| {
            element.parent().map(SyntaxElement::Node)
        });
        for element in ancestors {
            let kind = element.kind();
            if kind == RawSyntaxKind::from(SyntaxKind::LBRACE)
                || kind == RawSyntaxKind::from(SyntaxKind::RBRACE)
            {
                continue;
            }

            let is_suitable_element = RsSmartEnterProcessor::is_suitable_element(&element);
            let stop_at_parent = element.parent().is_some_and(|parent| {
                let kind = parent.kind();
                RsBlock::can_cast(kind) || RsFunction::can_cast(kind) || RsStructItem::can_cast(kind)
            });
            if is_suitable_element || stop_at_parent {
                return Some(element);
            }
        }
        None
    }

    pub fn do_not_step_into(&self, _element: &SyntaxElement) -> bool {
        true
    }

    pub fn process_default_enter(&self, db: &RoverDb, editor: &mut Editor) {
        plain_enter(db, editor)
    }

    pub fn is_suitable_element(element: &SyntaxElement) -> bool {
        let kind = element.kind();
        RsMatchArm::can_cast(kind)
            || RsTypeAlias::can_cast(kind)
            || RsTraitAlias::can_cast(kind)
            || RsConstant::can_cast(kind)
            || RsExternCrateItem::can_cast(kind)
    }
}

struct PlainEnterProcessor;

impl FixEnterProcessor for PlainEnterProcessor {
    fn do_enter(
        &self,
        db: &RoverDb,
        _at_caret: &SyntaxElement,
        _file: &RsFile,
        editor: &mut Editor,
        _modified: bool,
    ) -> bool {
        self.plain_enter(db, editor);
        true
    }
}

/// The leaf at the caret, or the one before it when the caret is at the end of a line,
/// IntelliJ's `SmartEnterProcessor.getStatementAtCaret`.
fn statement_at_caret(db: &RoverDb, editor: &Editor, file: &RsFile) -> Option<SyntaxElement> {
    todo!()
}
