//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RsElementBaseIntentionAction.kt

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::is_feature_enabled;
use rover_base::text::TextSize;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroArgument;
use rover_syntax::red::{SyntaxToken, TokenAtOffset};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::util::macros::IntentionInMacroUtil;

pub use crate::framework::action::RsElementBaseIntentionAction;

/// Whether `intention` is available at `element`, the leaf at the caret.
///
/// Inside a macro call the intention looks at the single element of the macro expansion the leaf
/// maps to, unless its macro handling strategy asks for the macro call itself; the check then
/// runs against a fake editor over the expansion, with the caret mapped into it.
pub fn is_intention_available<T: RsElementBaseIntentionAction>(
    db: &RoverDb,
    intention: &T,
    editor: &Editor,
    element: &SyntaxToken,
) -> bool {
    let Some(target) = find_target_element(db, intention, element) else {
        return false;
    };
    if target == *element {
        return intention
            .find_applicable_context(db, editor, &target)
            .is_some();
    }

    let Some(original_file) = containing_file(element) else {
        return false;
    };
    let Some(expanded_element) = enclosing_element(db, &target) else {
        return false;
    };
    let caret_in_element =
        i64::from(editor.caret_offset().raw()) - i64::from(element.text_range().start().raw());
    let Ok(caret_offset) =
        u32::try_from(i64::from(target.text_range().start().raw()) + caret_in_element)
    else {
        return false;
    };
    let mut original_editor = Editor::from_document(editor.document().clone());
    original_editor.move_caret_to_offset(editor.caret_offset());
    if let Some(selection) = editor.selection_range() {
        original_editor.set_selection(selection.start(), selection.end());
    }
    IntentionInMacroUtil::do_action_availability_check_inside_macro_expansion(
        db,
        &mut original_editor,
        &original_file,
        &expanded_element,
        TextSize::new(caret_offset),
        |fake_editor| {
            intention
                .find_applicable_context(db, fake_editor, &target)
                .is_some()
        },
    )
}

/// Applies `intention` at `element`, the leaf at the caret, inside a copy of the macro expansion
/// if the intention works on macro expansions and the leaf belongs to a macro call.
pub fn invoke_intention<T: RsElementBaseIntentionAction>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    element: &SyntaxToken,
) {
    let Some(target) = find_target_element(ctx.db, intention, element) else {
        return;
    };
    if target != *element {
        let Some(original_file) = containing_file(element) else {
            return;
        };
        invoke_inside_macro_expansion(intention, ctx, &original_file, &target);
    } else {
        invoke_inner(intention, ctx, element);
    }
}

/// The element the intention works on: `element` itself if it is not inside a macro call or the
/// intention handles macro calls itself, otherwise the single element it expands to (`None` if
/// there are several or none, e.g. if the expansion failed).
fn find_target_element<T: RsElementBaseIntentionAction>(
    db: &RoverDb,
    intention: &T,
    element: &SyntaxToken,
) -> Option<SyntaxToken> {
    let Some(expanded_elements) = element.find_expansion_elements(db, &AttrCache::NoCache) else {
        return Some(element.clone());
    };
    let is_function_like = element
        .parent_ancestors()
        .any(|ancestor| RsMacroArgument::can_cast(ancestor.kind()));
    let strategy = if is_function_like {
        intention.function_like_macro_handling_strategy()
    } else {
        intention.attribute_macro_handling_strategy()
    };
    if strategy == InvokeInside::MacroCall {
        return Some(element.clone());
    }
    if is_function_like && !is_feature_enabled(RsExperiments::INTENTIONS_IN_FN_LIKE_MACROS) {
        return Some(element.clone());
    }
    let mut expanded_elements = expanded_elements.into_iter();
    let single = expanded_elements.next()?;
    expanded_elements.next().is_none().then_some(single)
}

fn invoke_inner<T: RsElementBaseIntentionAction>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    element: &SyntaxToken,
) {
    let db = ctx.db;
    let Some(editor) = ctx.editor.as_deref() else {
        return;
    };
    let Some(applicable) = intention.find_applicable_context(db, editor, element) else {
        return;
    };
    intention.invoke(ctx, applicable);
}

fn invoke_inside_macro_expansion<T: RsElementBaseIntentionAction>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    original_file: &RsFileBase,
    expanded_element: &SyntaxToken,
) {
    let db = ctx.db;
    let Some(expanded_leaf) = enclosing_element(db, expanded_element) else {
        return;
    };
    let offset_in_element =
        expanded_element.text_range().start() - expanded_leaf.psi().text_range().start();
    IntentionInMacroUtil::run_action_inside_macro_expansion_copy(
        db,
        ctx.editor.as_deref_mut(),
        original_file,
        &expanded_leaf,
        |editor_copy, element_copy| {
            let Some(element_copy) = token_in_copy(db, element_copy, offset_in_element) else {
                return false;
            };
            let mut copy_ctx = ActionContext {
                db,
                editor: editor_copy,
                ui: None,
                transaction: PsiTransaction::new(),
            };
            invoke_inner(intention, &mut copy_ctx, &element_copy);
            let editor_modified = copy_ctx
                .editor
                .as_deref()
                .is_some_and(|editor| editor.document().is_modified());
            if editor_modified || copy_ctx.transaction.has_pending_edits() {
                if let Err(err) = copy_ctx.commit() {
                    tracing::error!("failed to commit changes in a macro expansion copy: {err}");
                    return false;
                }
            }
            true
        },
    );
}

fn containing_file(element: &SyntaxToken) -> Option<RsFileBase> {
    RsFileBase::from_root(&element.parent()?.root())
}

/// The closest element containing the leaf `token`, standing for it where an element is required.
fn enclosing_element(db: &RoverDb, token: &SyntaxToken) -> Option<AnyRsElement> {
    PsiNode::new(RsNode::from(token.parent()?))
        .ancestors(db)
        .find_map(AnyRsElement::from_psi_node)
}

/// The leaf of `element`, the counterpart of the leaf at `offset_in_element` in the element
/// the copy was made from.
fn token_in_copy(
    db: &RoverDb,
    element: &AnyRsElement,
    offset_in_element: TextSize,
) -> Option<SyntaxToken> {
    let node = element.psi().syntax(db);
    let offset = node.text_range().start() + offset_in_element;
    match node.token_at_offset(offset) {
        TokenAtOffset::None => None,
        TokenAtOffset::Single(token) => Some(token),
        TokenAtOffset::Between(_, right) => Some(right),
    }
}
