//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsReprCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::types::ty::TyInteger;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsEnumItem, RsMetaItem, RsPath, RsStructItem};
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the layouts in `#[repr(...)]` of structs, enums and unions.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsReprCompletionProvider;

impl CompletionProvider for RsReprCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(owner) = parameters
            .position
            .parent_ancestors()
            .find(|node| RsStructItem::can_cast(node.kind()) || RsEnumItem::can_cast(node.kind()))
        else {
            return;
        };
        let is_struct = RsStructItem::can_cast(owner.kind());
        let is_enum = RsEnumItem::can_cast(owner.kind());

        // Layouts common to struct, enum and union
        if is_struct || is_enum {
            add_layouts(result, ["C", "transparent", "align()"]);
        }

        // Layouts specific to enum
        if is_enum {
            add_layouts(result, TyInteger::NAMES);
        }

        // Layouts specific to struct or union
        if is_struct {
            add_layouts(result, ["packed", "packed()", "simd"]);
        }
    }
}

fn add_layouts<'a>(result: &mut CompletionResultSet, layouts: impl IntoIterator<Item = &'a str>) {
    for layout in layouts {
        let mut element = LookupElement::create(layout);
        if layout.ends_with("()") {
            // If the attribute name ends in parentheses, put the caret in-between those parentheses.
            element = element.with_insert_handler(move_caret_into_parentheses);
        }
        result.add_element(element);
    }
}

fn move_caret_into_parentheses(context: &mut InsertionContext<'_>, _: &LookupElement) {
    context.editor.move_caret_relatively(-1);
}

impl RsCompletionProvider for RsReprCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        let owner = psi_element_of::<RsStructItem>().or(psi_element_of::<RsEnumItem>());
        psi_element()
            .with_parent(psi_element_of::<RsPath>().with_parent(
                psi_element_of::<RsMetaItem>().with_super_parent(
                    2,
                    RsPsiPattern::root_meta_item_with_key(Some("repr"), Some(owner)),
                ),
            ))
            .into()
    }
}
