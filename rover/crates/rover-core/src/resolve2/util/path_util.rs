//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/PathUtil.kt

use smol_str::SmolStr;

use crate::stubs::stub_implementations::RsStubNode;

/// Receives the leaf use specks of a use item, see [`PathUtilExt::for_each_leaf_speck`].
pub trait RsLeafUseSpeckConsumer {
    /// `offset_in_expansion` is the start offset of the first path of the speck's use tree, or
    /// `-1` if it has no path.
    fn consume(
        &mut self,
        use_path: Vec<SmolStr>,
        alias: Option<SmolStr>,
        is_star_import: bool,
        offset_in_expansion: i32,
    );
}

impl<F> RsLeafUseSpeckConsumer for F
where
    F: FnMut(Vec<SmolStr>, Option<SmolStr>, bool, i32),
{
    fn consume(
        &mut self,
        use_path: Vec<SmolStr>,
        alias: Option<SmolStr>,
        is_star_import: bool,
        offset_in_expansion: i32,
    ) {
        self(use_path, alias, is_star_import, offset_in_expansion)
    }
}

pub trait PathUtilExt {
    /// Calls `consumer` for every leaf use speck of this `RsUseItemStub`, e.g. for `foo::bar`
    /// and `foo::baz` in `use foo::{bar, baz};`.
    fn for_each_leaf_speck(&self, consumer: &mut impl RsLeafUseSpeckConsumer);

    /// The segments of this `RsPathStub`, starting with an empty segment for an absolute path
    /// (`::foo::bar`), or `None` if the path is incomplete.
    fn get_path_with_adjusted_dollar_crate(&self) -> Option<Vec<SmolStr>>;

    /// The segments of the restriction path of this `RsVisStub` without the leading `crate` or
    /// `::`, or `None` if the path is incomplete.
    fn get_restricted_path(&self) -> Option<Vec<SmolStr>>;
}

impl PathUtilExt for RsStubNode<'_> {
    fn for_each_leaf_speck(&self, consumer: &mut impl RsLeafUseSpeckConsumer) {
        todo!()
    }

    fn get_path_with_adjusted_dollar_crate(&self) -> Option<Vec<SmolStr>> {
        todo!()
    }

    fn get_restricted_path(&self) -> Option<Vec<SmolStr>> {
        todo!()
    }
}

/// Visits the leaf specks of the use tree `use_speck` (an `RsUseSpeckStub`), whose ancestor
/// specks contributed `segments`. `base_path` is the first path of the use tree.
fn for_each_leaf_speck(
    use_speck: RsStubNode<'_>,
    consumer: &mut impl RsLeafUseSpeckConsumer,
    segments: &mut Vec<SmolStr>,
    is_root_speck: bool,
    base_path: Option<RsStubNode<'_>>,
) {
    todo!()
}

/// Appends the segments of `path` (an `RsPathStub`) to `segments`. Returns `false` if the path
/// is incomplete (has empty segments), e.g. `use std::;`.
fn add_path_segments(path: RsStubNode<'_>, segments: &mut Vec<SmolStr>) -> bool {
    todo!()
}
