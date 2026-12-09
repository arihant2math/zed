//! Name resolution: `findElementWithDataAndOffsetInEditor<RsReferenceElement>` followed by
//! `reference.resolve()`/`multiResolve()`, and the `//X` targets of resolve tests.

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{PsiElementExt, RsReferenceElement};
use rover_db::RoverDb;
use rover_ide::framework::{Editor, find_element_at};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxNode;
use rover_test_harness::hooks::{HookError, HookResult, ResolveOutcome, ResolvedElement};

/// The syntax tree of a Rust file.
pub fn rust_root(db: &RoverDb, file: FileId) -> HookResult<SyntaxNode> {
    db.rust_syntax(file)
        .ok_or_else(|| HookError::Failed(format!("{file:?} is not a Rust file")))
}

/// The innermost node containing `offset` and accepted by `accept`, like
/// `PsiTreeUtil.getParentOfType(file.findElementAt(offset), T::class, false)`.
pub fn innermost_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    accept: impl Fn(&PsiNode<RsNode>) -> bool,
) -> HookResult<Option<PsiNode<RsNode>>> {
    let root = rust_root(db, file)?;
    let Some(token) = find_element_at(&root, offset) else {
        return Ok(None);
    };
    Ok(token
        .parent_ancestors()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .find(|node| accept(node)))
}

fn resolved_element(db: &RoverDb, element: &AnyRsElement) -> ResolvedElement {
    let file = element
        .contextual_file(db)
        .and_then(|it| it.rs_file_skipping_code_fragments(db))
        .and_then(|it| it.path(db))
        .unwrap_or_else(|| rover_base::vfs::VfsPath::new_memory("/<unknown>"));
    let psi = element.psi();
    let text = match psi.file_id() {
        Some(file_id) if !db.is_ast_loaded(file_id) => format!("{:?}", psi.kind()),
        _ => psi.text(db),
    };
    ResolvedElement {
        key: Some(element.node_key()),
        file,
        package: None,
        text,
    }
}

pub fn resolve_at(db: &RoverDb, file: FileId, offset: TextSize) -> HookResult<ResolveOutcome> {
    let Some(element) = innermost_at(db, file, offset, |it| it.is_reference_element())? else {
        return Ok(ResolveOutcome::NoReference);
    };
    let Some(reference) = element.reference(db) else {
        return Ok(ResolveOutcome::NoReference);
    };
    if let Some(resolved) = reference.resolve(db) {
        return Ok(ResolveOutcome::Resolved(resolved_element(db, &resolved)));
    }
    let variants = reference.multi_resolve(db);
    Ok(match variants.as_slice() {
        [] => ResolveOutcome::Unresolved,
        _ => {
            ResolveOutcome::Ambiguous(variants.iter().map(|it| resolved_element(db, it)).collect())
        }
    })
}

pub fn named_element_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<NodeKey>> {
    Ok(innermost_at(db, file, offset, |it| {
        AnyRsNamedElement::can_cast(it.raw_kind())
    })?
    .map(|it| it.node_key()))
}

/// `TargetElementUtil.adjustOffset`: the offset of the identifier the caret is at or right
/// after.
pub fn adjust_offset(text: &str, offset: TextSize) -> TextSize {
    let is_identifier_part = |offset: usize| {
        text[offset..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    };
    let offset = usize::from(offset);
    let corrected = if offset >= text.len() || !is_identifier_part(offset) {
        offset.checked_sub(1)
    } else {
        Some(offset)
    };
    let adjusted = corrected
        .filter(|it| text.is_char_boundary(*it) && is_identifier_part(*it))
        .unwrap_or(offset);
    TextSize::new(adjusted as u32)
}

/// `TargetElementUtil.findTargetElement(editor, REFERENCED_ELEMENT | ELEMENT_NAME_ACCEPTED)`:
/// the element the reference at the caret resolves to, or the named element whose name is at
/// the caret.
pub fn find_target_element(db: &RoverDb, editor: &Editor) -> Option<AnyRsElement> {
    let root = db.rust_syntax(editor.file_id())?;
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let token = find_element_at(&root, offset)?;
    for node in token.parent_ancestors() {
        let element = PsiNode::new(RsNode::from(node.clone()));
        if !element.is_reference_element() {
            continue;
        }
        let Some(reference) = element.reference(db) else {
            continue;
        };
        let range = reference.range_in_element(db) + node.text_range().start();
        if range.contains_inclusive(offset) {
            return reference.resolve(db);
        }
    }
    let is_name = matches!(
        SyntaxKind::from_raw(token.kind()),
        Some(SyntaxKind::IDENTIFIER | SyntaxKind::QUOTE_IDENTIFIER)
    );
    let parent = PsiNode::new(RsNode::from(token.parent()?));
    (is_name && AnyRsNamedElement::can_cast(parent.raw_kind()))
        .then(|| AnyRsElement::from_psi_node(parent))
        .flatten()
}
