//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsFnMainCompletionProvider.kt

use rover_base::icons::RsIcons;
use rover_base::text::TextSize;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::{AnyRsItemElement, PsiNode};
use rover_core::psi::ext::{PsiElementSyntaxElementExt, RsElementExt, RsItemsOwnerExt};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::pattern::{ProcessingContext, psi_element};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::completion::lookup_elements::{
    LookupElementsInsertionContextExt, LookupElementsLookupElementExt,
};
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::RsLookupElementProperties;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};
use crate::framework::editor_ext::EditorExt;

/// Completes `fn main() {}` in an incomplete function declaration at the root of a crate that
/// can have a `main` function but doesn't have one yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFnMainCompletionProvider;

impl CompletionProvider for RsFnMainCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let element = &parameters.position;
        if !Self::should_add_completion(db, element) {
            return;
        }

        let has_fn_keyword = SyntaxElement::from(element.clone())
            .get_prev_non_whitespace_sibling()
            .is_some_and(|it| it.kind() == SyntaxKind::FN.raw());
        let fn_prefix = if has_fn_keyword { "" } else { "fn " };

        let lookup = LookupElement::create(format!("{fn_prefix}main() {{\n    \n}}"))
            .with_presentable_text(format!("{fn_prefix}main() {{ ... }}"))
            .with_icon(RsIcons::FUNCTION)
            .with_insert_handler(|context: &mut InsertionContext<'_>, _: &LookupElement| {
                let Some(function) = context.get_element_of_type::<PsiNode<RsFunction>>(false)
                else {
                    return;
                };
                let Some(offset) = context.tail_offset().checked_sub(TextSize::of("\n}")) else {
                    return;
                };
                let db = context.db;
                context
                    .editor
                    .move_caret_to_offset_with_context(db, &function, offset);
            });
        result.add_element(lookup.to_rs_lookup_element(RsLookupElementProperties {
            is_full_line_completion: true,
            ..RsLookupElementProperties::default()
        }));
    }
}

impl RsCompletionProvider for RsFnMainCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with("Is incomplete function declaration", |element| {
                let Some(parent) = element.parent() else {
                    return false;
                };
                match parent.kind() {
                    // fn/*caret*/
                    kind if kind == SyntaxKind::FILE.raw() => {
                        prev_leaf_skipping_whitespace(element)
                            .is_none_or(|it| it.kind() != SyntaxKind::ERROR.raw())
                    }
                    // fn m/*caret*/
                    kind if kind == SyntaxKind::FUNCTION.raw() => {
                        let Some(function) = RsFunction::cast(parent.clone()) else {
                            return false;
                        };
                        function
                            .syntax()
                            .children()
                            .all(|it| it.kind() != SyntaxKind::BLOCK.raw())
                            && function.type_parameter_list().is_none()
                            && function.value_parameter_list().is_none()
                            && parent
                                .parent()
                                .is_some_and(|it| it.kind() == SyntaxKind::FILE.raw())
                    }
                    _ => false,
                }
            })
            .into()
    }
}

impl RsFnMainCompletionProvider {
    /// Whether `element` is in the root module of a crate that can have a `main` function and
    /// doesn't have one.
    fn should_add_completion(db: &RoverDb, element: &SyntaxToken) -> bool {
        // inside root of binary crate
        let Some(root) = element.parent().map(|it| it.root()) else {
            return false;
        };
        let Some(file) = RsFileBase::from_root(&root)
            .map(|it| it.original_file(db))
            .and_then(|it| it.as_file().cloned())
        else {
            return false;
        };
        let crate_ = file.containing_crate(db);
        if crate_.root_mod(db).as_ref() != Some(&file) {
            return false;
        }
        if !crate_.kind().can_have_main_function() {
            return false;
        }

        // doesn't have main function
        file.psi_node()
            .expanded_items_cached(db)
            .named
            .get("main")
            .is_none_or(|items| {
                items
                    .iter()
                    .all(|it| !matches!(it, AnyRsItemElement::Function(_)))
            })
    }
}

/// The nearest preceding leaf that is not whitespace, IntelliJ's `prevLeaf { it !is PsiWhiteSpace }`.
/// Empty error elements count as leaves.
fn prev_leaf_skipping_whitespace(element: &SyntaxElement) -> Option<SyntaxElement> {
    let mut current = element.clone();
    loop {
        let Some(mut prev) = current.prev_sibling_or_token() else {
            current = current.parent()?.into();
            continue;
        };
        while let SyntaxElement::Node(node) = &prev {
            let Some(last) = node.last_child_or_token() else {
                break;
            };
            prev = last;
        }
        if prev.kind() != SyntaxKind::WHITE_SPACE.raw() {
            return Some(prev);
        }
        current = prev;
    }
}
