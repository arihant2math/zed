//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineFunction/RsInlineFunctionHandler.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{
    RsElementExt, RsFunctionExt, RsNameIdentifierOwner, RsNamedElement, RsReferenceElement,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::resolve::ref_::RsReference;
use rover_db::index::SourceRootKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsMethodCall, RsPath, RsUseItem};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use super::rs_inline_function_processor::RsInlineFunctionProcessor;
use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::framework::refactoring::{
    InlineData, InlineMode, InlineSymbolKind, InlineUi, RefactoringContext, RefactoringHandler,
};

/// The "Inline" refactoring of functions and methods.
pub struct RsInlineFunctionHandler;

impl RsInlineFunctionHandler {
    pub fn is_enabled_on_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.can_inline_element(db, element)
    }

    /// Inlines `element`, a function, at the reference under the caret of `ctx.editor`, or
    /// everywhere if there is no reference under the caret.
    pub fn inline_element(&self, ctx: &mut RefactoringContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let Some(function) = element.cast::<PsiNode<RsFunction>>() else {
            return;
        };

        let offset = adjust_offset(ctx.editor.text(), ctx.editor.caret_offset());
        let reference = ctx
            .file
            .as_file()
            .and_then(|file| find_reference_at(db, &file.syntax(db), offset));

        if RsInlineFunctionProcessor::does_function_have_multiple_returns(db, &function) {
            self.error_hint(
                ctx.editor,
                RsBundle::message(
                    "dialog.message.cannot.inline.function.with.more.than.one.exit.points",
                    &[],
                ),
            );
            return;
        }

        let mut allow_inline_this_only = false;
        if RsInlineFunctionProcessor::is_function_recursive(db, &function) {
            if reference.is_some() {
                allow_inline_this_only = true;
            } else {
                self.error_hint(
                    ctx.editor,
                    RsBundle::message(
                        "dialog.message.cannot.inline.function.with.recursive.calls",
                        &[],
                    ),
                );
                return;
            }
        }

        if let Some(reference) = &reference
            && RsInlineFunctionProcessor::check_if_loop_condition(
                db,
                &function,
                &reference.element(),
            )
        {
            self.error_hint(
                ctx.editor,
                RsBundle::message(
                    "dialog.message.cannot.inline.multiline.function.into.while.loop.condition",
                    &[],
                ),
            );
            return;
        }

        if function.block(db).is_none() {
            self.error_hint(
                ctx.editor,
                RsBundle::message("dialog.message.cannot.inline.empty.function", &[]),
            );
            return;
        }

        if !is_unit_test_mode() {
            self.show_inline_dialog(ctx, function, reference, allow_inline_this_only);
        } else {
            let processor = RsInlineFunctionProcessor::new(function, reference, false, true);
            run_processor(ctx, &processor);
        }
    }

    pub fn can_inline_element_in_editor(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        _editor: Option<&Editor>,
    ) -> bool {
        self.can_inline_element(db, element)
    }

    /// Whether `element` is a function whose navigation element is a function too.
    pub fn can_inline_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        element
            .cast::<PsiNode<RsFunction>>()
            .is_some_and(|function| {
                function
                    .find_navigation_target_if_macro_expansion(db)
                    .is_none()
            })
    }

    /// Asks the user how to inline `function` and runs the refactoring.
    fn show_inline_dialog(
        &self,
        ctx: &mut RefactoringContext<'_>,
        function: PsiNode<RsFunction>,
        reference: Option<Box<dyn RsReference>>,
        allow_inline_this_only: bool,
    ) {
        let db = ctx.db;
        let invoked_on_reference = reference.is_some();
        let writable = is_writable(db, &function);
        let occurrences_count = get_number_of_occurrences(db, &function);
        let might_have_multiple_occurrences = occurrences_count < 0 || occurrences_count > 1;
        let data = InlineData {
            symbol_kind: if function.is_method(db) {
                InlineSymbolKind::Method
            } else {
                InlineSymbolKind::Function
            },
            name: function
                .name(db)
                .map(|it| it.to_string())
                .unwrap_or_default(),
            occurrences_count,
            is_writable: writable,
            invoked_on_reference,
            allow_inline_this_only,
            allow_keep_declaration: writable
                && (might_have_multiple_occurrences || !invoked_on_reference),
        };
        let Some(mode) = ctx.ui.choose_inline_mode(data) else {
            return;
        };

        let inline_this_only = allow_inline_this_only || mode == InlineMode::InlineThisOnly;
        let remove_definition = mode == InlineMode::InlineAllAndRemove && writable;
        let processor = RsInlineFunctionProcessor::new(
            function,
            reference,
            inline_this_only,
            remove_definition,
        );
        run_processor(ctx, &processor);
    }

    fn error_hint(&self, editor: &mut Editor, message: String) {
        editor.show_error_hint(message);
    }
}

impl RefactoringHandler for RsInlineFunctionHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        let Some(file) = file.as_file() else {
            return false;
        };
        let offset = adjust_offset(editor.text(), element.text_range().start());
        find_target_function(db, &file.syntax(db), offset, Some(element)).is_some_and(|function| {
            self.can_inline_element_in_editor(db, &function.into_element(), Some(editor))
        })
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let db = ctx.db;
        let Some(file) = ctx.file.as_file() else {
            return;
        };
        let offset = adjust_offset(ctx.editor.text(), ctx.editor.caret_offset());
        let Some(function) = find_target_function(db, &file.syntax(db), offset, None) else {
            return;
        };
        let element = function.into_element();
        if self.can_inline_element_in_editor(db, &element, Some(&*ctx.editor)) {
            self.inline_element(ctx, &element);
        }
    }
}

trait IntoElement {
    fn into_element(self) -> AnyRsElement;
}

impl IntoElement for PsiNode<RsFunction> {
    fn into_element(self) -> AnyRsElement {
        AnyRsElement::from_psi_node(self.psi()).expect("invariant: a function is an element")
    }
}

fn run_processor(ctx: &mut RefactoringContext<'_>, processor: &RsInlineFunctionProcessor) {
    if let Err(error) = processor.run(ctx) {
        tracing::error!("cannot inline the function: {error}");
    }
}

fn is_writable(db: &RoverDb, element: &impl PsiElement) -> bool {
    element
        .psi()
        .file_id()
        .is_some_and(|file_id| db.source_root(file_id) != SourceRootKind::MacroExpansion)
}

/// The number of references to `function` that are not imports, or `-1` if there are too many
/// of them.
fn get_number_of_occurrences(db: &RoverDb, function: &PsiNode<RsFunction>) -> i32 {
    if function.name(db).is_none() {
        return -1;
    }
    let count = function
        .search_references(db, Some(GlobalSearchScope::Project))
        .into_iter()
        .filter(|reference| {
            reference
                .element()
                .ancestor_strict::<PsiNode<RsUseItem>>(db)
                .is_none()
        })
        .count();
    count.try_into().unwrap_or(i32::MAX)
}

/// The function the caret at `offset` is at: the function referenced at the offset or the
/// function whose name is at the offset. `token` is the leaf at the offset, if known.
fn find_target_function(
    db: &RoverDb,
    root: &SyntaxNode,
    offset: TextSize,
    token: Option<&SyntaxToken>,
) -> Option<PsiNode<RsFunction>> {
    if let Some(function) = find_reference_at(db, root, offset)
        .and_then(|reference| reference.resolve(db))
        .and_then(|resolved| resolved.cast::<PsiNode<RsFunction>>())
    {
        return Some(function);
    }
    let token = match token {
        Some(token) => token.clone(),
        None => find_element_at(root, offset)?,
    };
    token.parent_ancestors().find_map(|node| {
        let function = PsiNode::new(RsFunction::cast(node)?);
        let identifier = function.name_identifier(db)?;
        (identifier.text_range() == token.text_range()).then_some(function)
    })
}

/// The reference to a function at `offset`, IntelliJ's `PsiFile.findReferenceAt`.
fn find_reference_at(
    db: &RoverDb,
    root: &SyntaxNode,
    offset: TextSize,
) -> Option<Box<dyn RsReference>> {
    let token = find_element_at(root, offset)?;
    token.parent_ancestors().find_map(|node| {
        let reference = reference_of(db, &node)?;
        let range = reference.range_in_element(db);
        let offset_in_element = offset - node.text_range().start();
        (range.start() <= offset_in_element && offset_in_element <= range.end())
            .then_some(reference)
    })
}

fn reference_of(db: &RoverDb, node: &SyntaxNode) -> Option<Box<dyn RsReference>> {
    match SyntaxKind::from_raw(node.kind())? {
        SyntaxKind::PATH => {
            let reference = PsiNode::new(RsPath::cast(node.clone())?).reference(db)?;
            Some(reference as Box<dyn RsReference>)
        }
        SyntaxKind::METHOD_CALL => PsiNode::new(RsMethodCall::cast(node.clone())?).reference(db),
        _ => None,
    }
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
