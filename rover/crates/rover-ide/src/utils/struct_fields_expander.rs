//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/StructFieldsExpander.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::{
    RsPat, RsPatBinding, RsPatStruct, RsPatTupleStruct, RsStructLiteral,
};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;

/// Adds the fields missing in `struct_literal` with default values (built recursively for
/// nested structs if `recursive`), then lets the user edit the values with a template if the
/// action runs in an editor.
pub fn add_missing_fields_to_struct_literal(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    struct_literal: &PsiNode<RsStructLiteral>,
    recursive: bool,
) {
    todo!()
}

/// Replaces `..` in a struct pattern with the missing fields, keeping the order of the
/// declaration where possible.
pub fn expand_struct_fields(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    pat_struct: &PsiNode<RsPatStruct>,
) {
    todo!()
}

/// Replaces `..` in a tuple struct pattern with `_0`, `_1`, ... bindings for the missing
/// fields, then lets the user rename them with a template if the action runs in an editor.
pub fn expand_tuple_struct_fields(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    pat_tuple: &PsiNode<RsPatTupleStruct>,
) {
    todo!()
}

fn create_tuple_struct_missing_fields(factory: &RsPsiFactory, amount: usize) -> Vec<RsPatBinding> {
    (0..amount)
        .map(|i| factory.create_pat_binding(&format!("_{i}"), false, false))
        .collect()
}

fn add_fields_to_pat(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    pat: &RsPat,
    fields: &[SyntaxElement],
    has_trailing_comma: bool,
) {
    todo!()
}

/// The element after which missing fields are inserted: the one before `..` if there is
/// one, otherwise the last element of the pattern body, followed by a newly inserted comma
/// if it is not a leaf.
fn determine_or_create_anchor(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    pat: &RsPat,
) -> SyntaxElement {
    todo!()
}
