//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/PathUtil.kt

use rover_syntax::generated::SyntaxKind::USE_SPECK;
use smol_str::SmolStr;

use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload};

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
        let Some(root_use_speck) = self.find_child_by_kind(USE_SPECK) else {
            return;
        };
        let mut segments = Vec::new();
        for_each_leaf_speck(root_use_speck, consumer, &mut segments, true, None);
    }

    fn get_path_with_adjusted_dollar_crate(&self) -> Option<Vec<SmolStr>> {
        let mut segments = Vec::new();
        add_path_segments(*self, &mut segments).then_some(segments)
    }

    fn get_restricted_path(&self) -> Option<Vec<SmolStr>> {
        let path = self
            .vis_restriction_path()
            .expect("invariant: no visibility restriction");
        let mut segments = Vec::new();
        if !add_path_segments(path, &mut segments) {
            return None;
        }
        if segments
            .first()
            .is_some_and(|first| first.is_empty() || first == "crate")
        {
            segments.remove(0);
        }
        Some(segments)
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
    let path = use_speck.path();
    let use_group = use_speck.use_group();
    let (is_star_import, has_colon_colon) = match use_speck.payload() {
        RsStubPayload::UseSpeck(stub) => (stub.is_star_import, stub.has_colon_colon),
        _ => (false, false),
    };

    if path.is_none() && is_root_speck {
        // e.g. `use ::*;` and `use ::{aaa, bbb};`
        if has_colon_colon {
            segments.push(SmolStr::new_static("crate"));
        }
        // We ignore `use *;` - https://github.com/sfackler/rust-openssl/blob/0a0da84f939090f72980c77f40199fc76245d289/openssl-sys/src/asn1.rs#L3
        // Note that `use ::*;` is correct in 2015 edition
        if !has_colon_colon && use_group.is_none() {
            return;
        }
    }

    let number_segments = segments.len();
    if let Some(path) = path
        && !add_path_segments(path, segments)
    {
        return;
    }

    let new_base_path = base_path.or(path);
    match use_group {
        None => {
            if !is_star_import
                && segments.len() > 1
                && segments.last().is_some_and(|it| it == "self")
            {
                segments.pop();
            }
            let alias = if is_star_import {
                Some(SmolStr::new_static("_"))
            } else {
                use_speck
                    .alias()
                    .and_then(|alias| alias.name())
                    .map(SmolStr::new)
            };
            let offset_in_expansion = new_base_path
                .and_then(|path| path.path_stub())
                .map_or(-1, |path| u32::from(path.start_offset) as i32);
            consumer.consume(segments.clone(), alias, is_star_import, offset_in_expansion);
        }
        Some(use_group) => {
            for child_speck in use_group.children() {
                for_each_leaf_speck(child_speck, consumer, segments, false, new_base_path);
            }
        }
    }

    segments.truncate(number_segments);
}

/// Appends the segments of `path` (an `RsPathStub`) to `segments`. Returns `false` if the path
/// is incomplete (has empty segments), e.g. `use std::;`.
fn add_path_segments(path: RsStubNode<'_>, segments: &mut Vec<SmolStr>) -> bool {
    let Some(stub) = path.path_stub() else {
        return false;
    };
    match path.path() {
        Some(subpath) => {
            if !add_path_segments(subpath, segments) {
                return false;
            }
        }
        // absolute path: `::foo::bar`
        //                 ~~~~~ this
        None if stub.has_colon_colon => segments.push(SmolStr::default()),
        None => {}
    }

    let Some(segment) = &stub.reference_name else {
        return false;
    };
    segments.push(segment.clone());
    true
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_syntax::generated::SyntaxKind::USE_ITEM;
    use rover_syntax::parser::parse_file;

    use super::*;
    use crate::stubs::stub_builder::RsStubBuilder;

    fn leaves(code: &str) -> Vec<(Vec<String>, Option<String>, bool)> {
        let root = parse_file(code, FileId(0)).syntax_node();
        let tree = RsStubBuilder::build(&root);
        let use_item = RsStubNode::root(&tree)
            .unwrap()
            .find_child_by_kind(USE_ITEM)
            .unwrap();
        let mut result = Vec::new();
        use_item.for_each_leaf_speck(&mut |path: Vec<SmolStr>, alias: Option<SmolStr>, star, _| {
            result.push((
                path.iter().map(|it| it.to_string()).collect(),
                alias.map(|it| it.to_string()),
                star,
            ));
        });
        result
    }

    #[test]
    fn use_trees() {
        assert_eq!(
            leaves("use foo::{bar as b, baz::{self, *}, qux::};"),
            [
                (vec!["foo".into(), "bar".into()], Some("b".into()), false),
                (vec!["foo".into(), "baz".into()], None, false),
                (vec!["foo".into(), "baz".into()], Some("_".into()), true),
            ]
        );
        assert_eq!(
            leaves("use ::{a, ::b};"),
            [
                (vec!["crate".into(), "a".into()], None, false),
                (vec!["crate".into(), "".into(), "b".into()], None, false),
            ]
        );
        assert!(leaves("use *;").is_empty());
    }
}
