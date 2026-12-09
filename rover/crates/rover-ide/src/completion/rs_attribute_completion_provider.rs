//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsAttributeCompletionProvider.kt

use std::sync::LazyLock;

use rover_base::icons::RsIcons;
use rover_base::text::TextSize;
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttr, AnyRsDocAndAttributeOwner, RsAttrExt, RsDocAndAttributeOwnerExt,
    RsMetaItemRsMetaItemPsiOrStubExt,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::pattern::{ProcessingContext, psi_element_of, psi_element_of_kind};
use rover_syntax::red::SyntaxNode;
use smol_str::SmolStr;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the names of built-in attributes applicable to the annotated item.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAttributeCompletionProvider;

#[derive(Debug, Clone)]
struct RustAttribute {
    name: &'static str,
    applies_to: DbPsiPattern,
}

static ATTRIBUTES: LazyLock<Vec<RustAttribute>> = LazyLock::new(|| {
    let attributes: [(DbPsiPattern, &'static str); 17] = [
        (
            RsPsiPattern::on_crate(),
            "crate_name crate_type feature() no_builtins no_main no_start no_std recursion_limit \
             type_length_limit windows_subsystem",
        ),
        (RsPsiPattern::on_extern_crate().into(), "macro_use no_link"),
        (
            RsPsiPattern::on_mod().into(),
            "no_implicit_prelude path macro_use",
        ),
        (
            RsPsiPattern::on_fn().into(),
            "main start test cold naked export_name link_section lang inline track_caller \
             panic_handler must_use target_feature()",
        ),
        (RsPsiPattern::on_test_fn().into(), "should_panic ignore"),
        (
            RsPsiPattern::on_proc_macro_fn(),
            "proc_macro proc_macro_derive() proc_macro_attribute",
        ),
        (RsPsiPattern::on_static_mut().into(), "thread_local"),
        (
            RsPsiPattern::on_extern_block().into(),
            "link_args link() linked_from",
        ),
        (
            RsPsiPattern::on_extern_block_decl().into(),
            "link_name linkage",
        ),
        (
            RsPsiPattern::on_struct().into(),
            "repr() unsafe_no_drop_flags derive() must_use",
        ),
        (RsPsiPattern::on_enum().into(), "repr() derive() must_use"),
        (RsPsiPattern::on_trait().into(), "must_use"),
        (RsPsiPattern::on_macro().into(), "macro_export"),
        (
            RsPsiPattern::on_static().into(),
            "export_name link_section used global_allocator",
        ),
        (
            RsPsiPattern::on_any_item().into(),
            "no_mangle doc cfg() cfg_attr() allow() warn() forbid() deny() deprecated",
        ),
        (RsPsiPattern::on_tuple_struct().into(), "simd"),
        (RsPsiPattern::on_struct_like().into(), "non_exhaustive"),
    ];
    attributes
        .into_iter()
        .flat_map(|(applies_to, names)| {
            names.split(' ').map(move |name| RustAttribute {
                name,
                applies_to: applies_to.clone(),
            })
        })
        .collect()
});

impl CompletionProvider for RsAttributeCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(attr) = context.get(&RsPsiPattern::META_ITEM_ATTR) else {
            return;
        };
        let attr = PsiNode::new(RsNode::from(SyntaxNode::clone(&attr)));
        let Some(owner) = AnyRsAttr::from_psi_node(attr).and_then(|attr| attr.owner(db)) else {
            return;
        };
        let element = AnyRsElement::from_psi_node(owner.psi());
        let meta_items = attr_meta_items(db, element.as_ref());
        let position = parameters.position_element();
        let suggestions = ATTRIBUTES
            .iter()
            .filter(|attribute| {
                attribute.applies_to.accepts(db, &position)
                    && !meta_items.iter().any(|item| item == attribute.name)
            })
            .map(|attribute| create_lookup_element(attribute.name));
        result.add_all_elements(suggestions);
    }
}

impl RsCompletionProvider for RsAttributeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .with_parent(
                psi_element_of::<RsPath>()
                    .with("Unqualified", |element| {
                        element
                            .as_node()
                            .cloned()
                            .and_then(RsPath::cast)
                            .is_some_and(|path| path.coloncolon().is_none())
                    })
                    .with_parent(RsPsiPattern::root_meta_item()),
            )
            .into()
    }
}

/// The item for the attribute `name`; a trailing `()` is inserted with the caret between the
/// parentheses.
fn create_lookup_element(name: &str) -> LookupElement {
    let item = match name.strip_suffix("()") {
        Some(name) => LookupElement::create(name).with_insert_handler(
            |context: &mut InsertionContext<'_>, _: &LookupElement| {
                let offset = context.selection_end_offset();
                insert_string(context, offset, "()");
                context.editor.move_caret_relatively(1);
            },
        ),
        None => LookupElement::create(name),
    };
    item.with_icon(RsIcons::ATTRIBUTE)
}

fn insert_string(context: &mut InsertionContext<'_>, offset: TextSize, text: &str) {
    if let Err(error) = context.editor.insert_string(offset, text) {
        tracing::error!("failed to insert `{text}` after a completion item: {error:?}");
    }
}

/// The names of the meta items of the attributes of `element`.
fn attr_meta_items(db: &RoverDb, element: Option<&AnyRsElement>) -> Vec<SmolStr> {
    let Some(owner) = element.and_then(|it| AnyRsDocAndAttributeOwner::from_psi_node(it.psi()))
    else {
        return Vec::new();
    };
    owner
        .query_attributes(db)
        .meta_items
        .iter()
        .filter_map(|item| item.name(db))
        .collect()
}
