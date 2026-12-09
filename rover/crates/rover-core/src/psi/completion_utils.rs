//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/Utils.kt
//!
//! Mapping elements of a file copy (the copy completion parses with the dummy identifier
//! inserted, or a copy of a code fragment) back to the original file, IntelliJ's
//! `CompletionUtil.getOriginalElement`.

use std::sync::Arc;

use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::TextEdit;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, PsiNodeRepr, RsNode};

/// The file a copy was made from, stored in the user data of the copy's root.
#[derive(Debug, Clone)]
pub struct OriginalFile {
    /// The root of the original file.
    pub root: PsiNode<RsNode>,
    /// The edit turning the text of the original file into the text of the copy, used to
    /// translate offsets of the copy back to the original (IntelliJ's `OffsetTranslator`).
    pub edit: TextEdit,
}

pub static ORIGINAL_FILE: Key<OriginalFile> = Key::new("ORIGINAL_FILE");

/// Marks the tree of `copy_root` as a copy of `original`.
pub fn set_original_file(copy_root: &SyntaxNode, original: OriginalFile) {
    copy_root
        .tree_root()
        .user_data()
        .put(&ORIGINAL_FILE, original);
}

/// The file the tree of `node` is a copy of, if it is one.
pub fn original_file(node: &SyntaxNode) -> Option<Arc<OriginalFile>> {
    node.tree_root().user_data().get(&ORIGINAL_FILE)
}

/// The element of the original file `element` is a copy of: `element` itself if its file is
/// not a copy, `None` if the element was changed by the copy or no longer exists.
pub fn original_element<T: PsiElement + FromPsiNode>(db: &RoverDb, element: &T) -> Option<T> {
    let psi = element.psi();
    let PsiNodeRepr::Ast(node) = psi.repr() else {
        return T::from_psi_node(psi);
    };
    let syntax = node.syntax();
    let Some(original) = original_file(syntax) else {
        return T::from_psi_node(psi);
    };
    if syntax.is_root()
        && let Some(file) = T::from_psi_node(original.root.clone())
    {
        return Some(file);
    }
    let range = syntax.text_range();
    let start = translate_offset(&original.edit, range.start())?;
    let end = translate_offset(&original.edit, range.end())?;
    let original_root = original.root.try_syntax(db)?;
    let found =
        find_element_of_kind_at_range(&original_root, syntax.kind(), TextRange::new(start, end))?;
    T::from_psi_node(PsiNode::new(RsNode::from(found)))
}

/// IntelliJ's `getOriginalOrSelf`.
pub fn original_or_self<T: PsiElement + FromPsiNode + Clone>(db: &RoverDb, element: &T) -> T {
    original_element(db, element).unwrap_or_else(|| element.clone())
}

/// Like [`original_element`], but only if the original element has ancestors of the same
/// kinds as `element`.
pub fn safe_get_original_element<T: PsiElement + FromPsiNode>(
    db: &RoverDb,
    element: &T,
) -> Option<T> {
    original_element(db, element)
        .filter(|original| are_ancestor_types_equals(db, original, element))
}

pub fn safe_get_original_or_self<T: PsiElement + FromPsiNode + Clone>(
    db: &RoverDb,
    element: &T,
) -> T {
    safe_get_original_element(db, element).unwrap_or_else(|| element.clone())
}

fn are_ancestor_types_equals(db: &RoverDb, psi1: &impl PsiElement, psi2: &impl PsiElement) -> bool {
    psi1.ancestors(db)
        .zip(psi2.ancestors(db))
        .all(|(a, b)| a.raw_kind() == b.raw_kind())
}

/// Maps an offset of the copy to the original file, IntelliJ's
/// `OffsetTranslator.translateOffset`: offsets strictly inside inserted text map to the
/// insertion point, offsets strictly inside replaced text have no counterpart.
fn translate_offset(edit: &TextEdit, offset: TextSize) -> Option<TextSize> {
    let offset = i64::from(u32::from(offset));
    let mut shift = 0i64;
    for indel in edit.iter() {
        let start = i64::from(u32::from(indel.delete.start()));
        let old_len = i64::from(u32::from(indel.delete.len()));
        let new_len = i64::try_from(indel.insert.len()).ok()?;
        let copy_start = start + shift;
        if copy_start < offset && offset < copy_start + new_len {
            return (old_len == 0).then(|| indel.delete.start());
        }
        if offset <= copy_start {
            break;
        }
        shift += new_len - old_len;
    }
    u32::try_from(offset - shift).ok().map(TextSize::new)
}

/// The outermost node of `kind` with exactly the range `range`, found by climbing from the
/// token at the start of the range, IntelliJ's `PsiTreeUtil.findElementOfClassAtRange`.
fn find_element_of_kind_at_range(
    root: &SyntaxNode,
    kind: RawSyntaxKind,
    range: TextRange,
) -> Option<SyntaxNode> {
    let leaf = root.token_at_offset(range.start()).right_biased()?;
    let of_kind = |node: &SyntaxNode| node.kind() == kind;
    let mut run = leaf.parent_ancestors().find(of_kind);
    let mut prev = run.clone();
    while let Some(node) = run {
        let node_range = node.text_range();
        if node_range.start() != range.start() || node_range.end() > range.end() {
            break;
        }
        run = node.ancestors().skip(1).find(of_kind);
        prev = Some(node);
    }
    prev.filter(|node| node.text_range() == range)
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::nodes::{RsFunction, RsPathExpr, RsStructItem};
    use rover_syntax::parser::parse_file_with_origin;
    use rover_syntax::red::TreeOrigin;

    use super::*;
    use crate::psi::element::test_utils::*;
    use crate::psi::element::{AnyRsMod, RsElement};
    use crate::psi::rs_file::RsFile;

    const ORIGINAL: &str = "struct S;\nfn main() {\n    foo\n}\n";

    #[test]
    fn translates_offsets_of_insertions_and_replacements() {
        let insertion = TextEdit::insert(TextSize::new(5), "xyz");
        assert_eq!(
            translate_offset(&insertion, TextSize::new(3)),
            Some(TextSize::new(3))
        );
        assert_eq!(
            translate_offset(&insertion, TextSize::new(5)),
            Some(TextSize::new(5))
        );
        assert_eq!(
            translate_offset(&insertion, TextSize::new(6)),
            Some(TextSize::new(5))
        );
        assert_eq!(
            translate_offset(&insertion, TextSize::new(8)),
            Some(TextSize::new(5))
        );
        assert_eq!(
            translate_offset(&insertion, TextSize::new(10)),
            Some(TextSize::new(7))
        );
        let replacement = TextEdit::replace(TextRange::new(2.into(), 4.into()), "abc");
        assert_eq!(translate_offset(&replacement, TextSize::new(3)), None);
        assert_eq!(
            translate_offset(&replacement, TextSize::new(5)),
            Some(TextSize::new(4))
        );
    }

    #[test]
    fn original_or_self_maps_copies_back() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", ORIGINAL);
        let original = RsFile::from_file_id(&db, file).unwrap();
        let offset = TextSize::new(ORIGINAL.find("foo").unwrap() as u32 + 3);
        let edit = TextEdit::insert(offset, "IntellijIdeaRulezzz");
        let copy = original.copy_with_edit(&db, edit).unwrap();
        let copy_root = copy.psi_node().syntax(&db);

        let function = copy_root.descendants().find_map(RsFunction::cast).unwrap();
        let function = PsiNode::new(function);
        let original_function = original_or_self(&db, &function);
        assert_ne!(original_function, function);
        assert_eq!(original_function.file_id(), Some(file));
        assert_eq!(original_function.text(&db), "fn main() {\n    foo\n}");
        assert!(safe_get_original_element(&db, &function).is_some());

        let structure = PsiNode::new(
            copy_root
                .descendants()
                .find_map(RsStructItem::cast)
                .unwrap(),
        );
        assert_eq!(original_or_self(&db, &structure).file_id(), Some(file));

        let path = PsiNode::new(copy_root.descendants().find_map(RsPathExpr::cast).unwrap());
        assert_eq!(path.text(&db), "fooIntellijIdeaRulezzz");
        let original_path = original_or_self(&db, &path);
        assert_eq!(original_path.file_id(), Some(file));
        assert_eq!(original_path.text(&db), "foo");

        let module = path.containing_mod(&db).unwrap();
        assert_eq!(module, AnyRsMod::from(original.psi_node().clone()));

        let unrelated = parse_file_with_origin(ORIGINAL, TreeOrigin::synthetic()).syntax_node();
        let unrelated = PsiNode::new(unrelated.descendants().find_map(RsFunction::cast).unwrap());
        assert_eq!(original_or_self(&db, &unrelated), unrelated);
    }
}
