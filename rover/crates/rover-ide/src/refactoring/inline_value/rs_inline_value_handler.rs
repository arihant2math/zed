//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineValue/RsInlineValueHandler.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement, PsiNode};
use rover_core::psi::ext::RsNamedElement;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::{RsConstant, RsExpr, RsLetDecl, RsPatBinding};

use crate::framework::editor::Editor;
use crate::framework::editor_ext::editor::EditorExt;
use crate::framework::refactoring::{InlineMode, RefactoringContext};
use crate::refactoring::inline_value::rs_inline_value_processor::RsInlineValueProcessor;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsInlineValueHandler;

impl RsInlineValueHandler {
    pub fn inline_element(&self, ctx: &mut RefactoringContext<'_>, element: &AnyRsElement) {
        todo!()
    }

    pub fn can_inline_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        todo!()
    }
}

static MOCK: Mutex<Option<InlineValueMode>> = Mutex::new(None);

pub fn with_mock_inline_value_mode(mock: InlineValueMode, action: impl FnOnce()) {
    struct ResetMock;

    impl Drop for ResetMock {
        fn drop(&mut self) {
            *MOCK.lock() = None;
        }
    }

    *MOCK.lock() = Some(mock);
    let _reset = ResetMock;
    action();
}

fn get_processor(context: InlineValueContext) -> RsInlineValueProcessor {
    let mock = if is_unit_test_mode() {
        *MOCK.lock()
    } else {
        None
    };
    let mode = mock.unwrap_or(InlineValueMode::InlineAllAndRemoveOriginal);
    RsInlineValueProcessor::new(context, mode)
}

fn get_context(
    db: &RoverDb,
    editor: &mut Editor,
    element: &AnyRsElement,
    reference: Option<Arc<dyn RsReference>>,
) -> Option<InlineValueContext> {
    todo!()
}

fn get_constant_context(
    db: &RoverDb,
    editor: &mut Editor,
    element: &AnyRsElement,
    reference: Option<Arc<dyn RsReference>>,
) -> Option<InlineValueContext> {
    todo!()
}

fn get_variable_decl_context(
    db: &RoverDb,
    editor: &mut Editor,
    element: &AnyRsElement,
    reference: Option<Arc<dyn RsReference>>,
) -> Option<InlineValueContext> {
    todo!()
}

/// What is inlined: the named element holding the value, the value, and the reference the
/// refactoring was invoked on, if any.
pub struct InlineValueContext {
    pub element: AnyRsNamedElement,
    pub expr: PsiNode<RsExpr>,
    pub reference: Option<Arc<dyn RsReference>>,
    pub kind: InlineValueContextKind,
}

pub enum InlineValueContextKind {
    Constant,
    Variable { decl: PsiNode<RsLetDecl> },
}

impl InlineValueContext {
    pub fn constant(
        constant: PsiNode<RsConstant>,
        expr: PsiNode<RsExpr>,
        reference: Option<Arc<dyn RsReference>>,
    ) -> InlineValueContext {
        InlineValueContext {
            element: constant.into(),
            expr,
            reference,
            kind: InlineValueContextKind::Constant,
        }
    }

    pub fn variable(
        variable: PsiNode<RsPatBinding>,
        decl: PsiNode<RsLetDecl>,
        expr: PsiNode<RsExpr>,
        reference: Option<Arc<dyn RsReference>>,
    ) -> InlineValueContext {
        InlineValueContext {
            element: variable.into(),
            expr,
            reference,
            kind: InlineValueContextKind::Variable { decl },
        }
    }

    /// Removes the inlined declaration.
    pub fn delete(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    pub fn type_(&self) -> &'static str {
        match self.kind {
            InlineValueContextKind::Variable { .. } => "variable",
            InlineValueContextKind::Constant => "constant",
        }
    }

    pub fn name(&self, db: &RoverDb) -> String {
        self.element
            .name(db)
            .map(|name| name.to_string())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InlineValueMode {
    InlineThisOnly,
    InlineAllAndKeepOriginal,
    InlineAllAndRemoveOriginal,
}

impl From<InlineMode> for InlineValueMode {
    fn from(mode: InlineMode) -> InlineValueMode {
        match mode {
            InlineMode::InlineThisOnly => InlineValueMode::InlineThisOnly,
            InlineMode::InlineAllAndKeep => InlineValueMode::InlineAllAndKeepOriginal,
            InlineMode::InlineAllAndRemove => InlineValueMode::InlineAllAndRemoveOriginal,
        }
    }
}

fn show_error_hint(editor: &mut Editor, message: String) {
    editor.show_error_hint(message);
}
