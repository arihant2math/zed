//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineValue/RsInlineValueHandler.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement, PsiElement, PsiNode};
use rover_core::psi::ext::{RsElementExt, RsNamedElement, RsReferenceElement};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstant, RsExpr, RsLetDecl, RsPat, RsPatBinding, RsPath, RsStructLiteralField,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::editor_ext::editor::EditorExt;
use crate::framework::refactoring::{
    InlineData, InlineMode, InlineSymbolKind, InlineUi, RefactoringContext,
};
use crate::refactoring::inline_value::rs_inline_value_processor::RsInlineValueProcessor;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsInlineValueHandler;

impl RsInlineValueHandler {
    /// Inlines `element`, asking the user for the inline mode unless in unit test mode.
    pub fn inline_element(&self, ctx: &mut RefactoringContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let mut reference = find_reference_at_caret(db, ctx.editor, &ctx.file);

        // if invoked directly on the target value, ignore the reference
        if reference
            .as_ref()
            .is_some_and(|reference| reference.element() == *element)
        {
            reference = None;
        }
        let Some(context) = get_context(db, ctx.editor, element, reference) else {
            return;
        };

        let processor = if is_unit_test_mode() {
            get_processor(context)
        } else {
            let data = InlineData {
                symbol_kind: match context.kind {
                    InlineValueContextKind::Constant => InlineSymbolKind::Constant,
                    InlineValueContextKind::Variable { .. } => InlineSymbolKind::Variable,
                },
                name: context.name(db),
                occurrences_count: context
                    .element
                    .search_references(db, None)
                    .len()
                    .try_into()
                    .unwrap_or(i32::MAX),
                is_writable: true,
                invoked_on_reference: context.reference.is_some(),
                allow_inline_this_only: false,
                allow_keep_declaration: true,
            };
            let Some(mode) = ctx.ui.choose_inline_mode(data) else {
                return;
            };
            RsInlineValueProcessor::new(context, mode.into())
        };

        let usages = processor.find_usages(db);
        if let Err(error) = processor.perform_refactoring(db, &usages, &mut ctx.transaction) {
            tracing::error!("cannot inline the {}: {error}", processor.context().type_());
        }
    }

    pub fn can_inline_element(&self, _db: &RoverDb, element: &AnyRsElement) -> bool {
        matches!(
            element.kind(),
            SyntaxKind::CONSTANT | SyntaxKind::PAT_BINDING
        )
    }
}

fn find_reference_at_caret(
    db: &RoverDb,
    editor: &Editor,
    file: &RsFileBase,
) -> Option<Arc<dyn RsReference>> {
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let token = find_element_at(&file.syntax(db), offset)?;
    token.parent_ancestors().find_map(|node| {
        let reference = reference_of(db, &node)?;
        let range = reference.range_in_element(db);
        let offset_in_element = offset - node.text_range().start();
        (range.start() <= offset_in_element && offset_in_element <= range.end())
            .then_some(reference)
    })
}

fn reference_of(db: &RoverDb, node: &SyntaxNode) -> Option<Arc<dyn RsReference>> {
    let reference: Box<dyn RsReference> = match SyntaxKind::from_raw(node.kind())? {
        SyntaxKind::PATH => PsiNode::new(RsPath::cast(node.clone())?).reference(db)?,
        SyntaxKind::STRUCT_LITERAL_FIELD => {
            PsiNode::new(RsStructLiteralField::cast(node.clone())?).reference(db)?
        }
        SyntaxKind::PAT_BINDING => PsiNode::new(RsPatBinding::cast(node.clone())?).reference(db)?,
        _ => return None,
    };
    Some(reference.into())
}

/// The offset of the identifier the caret is at or right after, like IntelliJ's
/// `TargetElementUtil.adjustOffset`.
fn adjust_offset(text: &str, offset: TextSize) -> TextSize {
    let is_identifier_part = |offset: usize| {
        text.as_bytes()
            .get(offset)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    };
    let offset = usize::from(offset);
    let corrected = if offset >= text.len() || !is_identifier_part(offset) {
        offset.checked_sub(1)
    } else {
        Some(offset)
    };
    let adjusted = corrected
        .filter(|offset| is_identifier_part(*offset))
        .unwrap_or(offset);
    TextSize::try_from(adjusted).expect("invariant: the offset is inside the document")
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
    get_variable_decl_context(db, editor, element, reference.clone())
        .or_else(|| get_constant_context(db, editor, element, reference))
}

fn get_constant_context(
    db: &RoverDb,
    editor: &mut Editor,
    element: &AnyRsElement,
    reference: Option<Arc<dyn RsReference>>,
) -> Option<InlineValueContext> {
    let constant = element.cast::<PsiNode<RsConstant>>()?;
    let Some(expr) = constant
        .try_syntax_node(db)
        .and_then(|constant| constant.expr())
    else {
        show_error_hint(
            editor,
            RsBundle::message(
                "dialog.message.cannot.inline.constant.without.expression",
                &[],
            ),
        );
        return None;
    };
    Some(InlineValueContext::constant(
        constant,
        PsiNode::new(expr),
        reference,
    ))
}

fn get_variable_decl_context(
    db: &RoverDb,
    editor: &mut Editor,
    element: &AnyRsElement,
    reference: Option<Arc<dyn RsReference>>,
) -> Option<InlineValueContext> {
    let binding = element.cast::<PsiNode<RsPatBinding>>()?;
    let decl = binding.ancestor_or_self::<PsiNode<RsLetDecl>>(db);
    let decl_node = decl.as_ref().and_then(|decl| decl.try_syntax_node(db));
    let Some((decl, decl_node, expr)) = decl.zip(decl_node).and_then(|(decl, node)| {
        let expr = node.expr()?;
        Some((decl, node, expr))
    }) else {
        show_error_hint(
            editor,
            RsBundle::message(
                "dialog.message.cannot.inline.variable.without.expression",
                &[],
            ),
        );
        return None;
    };
    if !matches!(decl_node.pat(), Some(RsPat::PatIdent(_))) {
        show_error_hint(
            editor,
            RsBundle::message(
                "dialog.message.cannot.inline.variable.without.identifier",
                &[],
            ),
        );
        return None;
    }
    Some(InlineValueContext::variable(
        binding,
        decl,
        PsiNode::new(expr),
        reference,
    ))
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
        let deleted = match &self.kind {
            InlineValueContextKind::Constant => self.element.psi().syntax(db),
            InlineValueContextKind::Variable { decl } => decl.syntax(db),
        };
        let mut editor = SyntaxEditor::new(deleted.clone());
        let deleted = SyntaxElement::from(deleted);
        match [
            deleted.prev_sibling_or_token(),
            deleted.next_sibling_or_token(),
        ] {
            [Some(whitespace), _] if is_whitespace(&whitespace) => {
                editor.delete_all(whitespace..=deleted)
            }
            [_, Some(whitespace)] if is_whitespace(&whitespace) => {
                editor.delete_all(deleted..=whitespace)
            }
            _ => editor.delete(deleted),
        }
        transaction.add_syntax_edit(editor).map(|_| ())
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

#[allow(clippy::enum_variant_names)]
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

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

fn show_error_hint(editor: &mut Editor, message: String) {
    editor.show_error_hint(message);
}
