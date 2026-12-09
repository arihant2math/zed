//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsAttributeCompletionProvider.kt

use std::sync::LazyLock;

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::AnyRsElement;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;
use smol_str::SmolStr;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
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
        (RsPsiPattern::on_mod().into(), "no_implicit_prelude path macro_use"),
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
        (RsPsiPattern::on_extern_block().into(), "link_args link() linked_from"),
        (RsPsiPattern::on_extern_block_decl().into(), "link_name linkage"),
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
        todo!()
    }
}

impl RsCompletionProvider for RsAttributeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

/// The item for the attribute `name`; a trailing `()` is inserted with the caret between the
/// parentheses.
fn create_lookup_element(name: &str) -> LookupElement {
    todo!()
}

/// The names of the meta items of the attributes of `element`.
fn attr_meta_items(db: &RoverDb, element: Option<&AnyRsElement>) -> Vec<SmolStr> {
    todo!()
}
