//! Navigation actions: finding the element at the caret the way `TargetElementUtil` does with
//! the Rust target element evaluator, and moving the caret to navigation targets.

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::macros::{RsExpandedElementPsiElementExt, name_identifier};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_ide::framework::{Editor, find_element_at};
use rover_ide::navigation::goto::{RsTargetElementEvaluator, RsTypeDeclarationProvider};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_test_harness::hooks::{HookError, HookResult};

use super::resolve::adjust_offset;

/// `TargetElementUtil.REFERENCED_ELEMENT_ACCEPTED`.
const REFERENCED_ELEMENT_ACCEPTED: u32 = 0x01;

/// `GotoTypeDeclarationAction`: moves the caret to the declaration of the type of the symbol at
/// the caret when there is exactly one.
pub fn goto_type_declaration(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(());
    };
    let declarations = find_symbol_types(db, &root, editor.text(), editor.caret_offset());
    let [declaration] = declarations.as_slice() else {
        return Ok(());
    };
    let Some((file_id, offset)) = navigation_offset(db, declaration) else {
        return Ok(());
    };
    if file_id != editor.file_id() {
        return Err(HookError::Unsupported(
            "navigation to another file than the one in the editor".to_owned(),
        ));
    }
    editor.move_caret_to_offset(offset);
    Ok(())
}

/// `GotoTypeDeclarationAction.findSymbolTypes`: the type declarations of the target element at
/// `offset`, or of the elements the reference at `offset` resolves to.
fn find_symbol_types(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
) -> Vec<AnyRsElement> {
    let flags = REFERENCED_ELEMENT_ACCEPTED | RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED;
    if let Some(target) = find_target_element(db, root, text, offset, flags) {
        return RsTypeDeclarationProvider
            .get_symbol_type_declarations(db, &target)
            .unwrap_or_default();
    }
    let Some(reference) = find_reference(db, root, text, offset) else {
        return Vec::new();
    };
    let mut types: Vec<AnyRsElement> = Vec::new();
    for element in reference.multi_resolve(db) {
        for declaration in RsTypeDeclarationProvider
            .get_symbol_type_declarations(db, &element)
            .unwrap_or_default()
        {
            if !types.contains(&declaration) {
                types.push(declaration);
            }
        }
    }
    types
}

/// `TargetElementUtilBase.findTargetElement(editor, flags, offset)`.
fn find_target_element(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
    flags: u32,
) -> Option<AnyRsElement> {
    let adjusted = adjust_offset(text, offset);
    let element = find_element_at(root, adjusted);
    if flags & REFERENCED_ELEMENT_ACCEPTED != 0
        && let Some(reference) = find_reference(db, root, text, offset)
        && let Some(referenced) = RsTargetElementEvaluator
            .get_element_by_reference(db, reference.as_ref(), flags)
            .or_else(|| reference.resolve(db))
    {
        return Some(referenced);
    }
    if flags & RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED != 0 {
        return named_element(db, &element?);
    }
    None
}

/// `TargetElementUtilBase.findReference`: the innermost reference at the adjusted `offset`, if
/// its range contains `offset` itself.
fn find_reference(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
) -> Option<Box<dyn RsReference>> {
    let adjusted = adjust_offset(text, offset);
    let token = find_element_at(root, adjusted)?;
    let (reference, element_start) = token.parent_ancestors().find_map(|node| {
        let element = PsiNode::new(RsNode::from(node.clone()));
        if !element.is_reference_element() {
            return None;
        }
        let reference = element.reference(db)?;
        let start = node.text_range().start();
        let range = reference.range_in_element(db) + start;
        range
            .contains_inclusive(adjusted)
            .then_some((reference, start))
    })?;
    let range = reference.range_in_element(db) + element_start;
    range.contains_inclusive(offset).then_some(reference)
}

/// `TargetElementUtilBase.getNamedElement`: the named element `token` is the name identifier
/// of.
fn named_element(db: &RoverDb, token: &SyntaxToken) -> Option<AnyRsElement> {
    if let Some(element) = RsTargetElementEvaluator.get_named_element(db, token) {
        return Some(element);
    }
    let parent = token
        .parent_ancestors()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .find(|node| AnyRsNamedElement::can_cast(node.raw_kind()))?;
    (text_offset(db, &parent) == token.text_range().start())
        .then(|| AnyRsElement::from_psi_node(parent))
        .flatten()
}

/// `PsiElement.getTextOffset`: the start of the name identifier, or of the element if it has
/// none.
fn text_offset(db: &RoverDb, element: &PsiNode<RsNode>) -> TextSize {
    name_identifier(db, element).map_or_else(
        || element.text_range().start(),
        |identifier| identifier.text_range().start(),
    )
}

/// Where navigating to `element` puts the caret: the text offset of its navigation element,
/// which is inside the macro call for elements expanded from macros.
fn navigation_offset(db: &RoverDb, element: &AnyRsElement) -> Option<(FileId, TextSize)> {
    let psi = element.psi();
    match psi.find_navigation_target_if_macro_expansion(db) {
        Some(SyntaxElement::Node(node)) => Some((node.file_id()?, node.text_range().start())),
        Some(SyntaxElement::Token(token)) => Some((token.file_id()?, token.text_range().start())),
        None => Some((psi.file_id()?, text_offset(db, &psi))),
    }
}
