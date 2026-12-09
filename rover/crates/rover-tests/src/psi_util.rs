//! PSI lookups of the hand-ported tests.

use rover_core::psi::element::{PsiNode, RsNode};
use rover_syntax::ast_traits::AstNode;
use rover_test_harness::fixture::TestFixture;

use crate::engine::resolve::innermost_at;

/// `findElementInEditor<T>()`: the innermost `T` at the `//^` marker of the opened file.
#[track_caller]
pub fn find_element_in_editor<T: AstNode>(fixture: &TestFixture) -> PsiNode<T> {
    let offset = fixture.find_marker("^").offset;
    find_element_at_offset(fixture, offset)
}

/// The innermost `T` at `offset` of the opened file, `findElementAt(offset)?.ancestorOrSelf<T>()`.
#[track_caller]
pub fn find_element_at_offset<T: AstNode>(
    fixture: &TestFixture,
    offset: rover_base::text::TextSize,
) -> PsiNode<T> {
    innermost_at(
        fixture.db(),
        fixture.file_id(),
        offset,
        |it: &PsiNode<RsNode>| it.cast::<T>().is_some(),
    )
    .expect("the opened file is a Rust file")
    .and_then(|it| it.cast::<T>())
    .unwrap_or_else(|| {
        panic!(
            "No element of type `{}` at the marker",
            std::any::type_name::<T>()
        )
    })
}
