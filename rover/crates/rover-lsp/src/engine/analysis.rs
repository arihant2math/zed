//! Finding the elements requests are about: the token at a position, the reference it is part
//! of, the declaration it names, and navigation targets of elements.

use rover_base::constants;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::macros::{RsExpandedElementPsiElementExt, name_identifier};
use rover_core::presentation::get_presentation;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::RsNamedElement;
use rover_core::resolve::ref_::{RsFormatCaptureReference, RsReference, reference_of};
use rover_db::RoverDb;
use rover_ide::framework::{FilePosition, NavigationTarget};
use rover_ide::navigation::goto::RsTargetElementEvaluator;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TokenAtOffset};
use rover_syntax::token_type::RS_COMMENTS;

/// The root of the syntax tree of a Rust file.
pub fn rust_root(db: &RoverDb, file_id: FileId) -> Option<SyntaxNode> {
    if !is_rust_file(db, file_id) {
        return None;
    }
    db.rust_syntax(file_id)
}

pub fn is_rust_file(db: &RoverDb, file_id: FileId) -> bool {
    db.file_path(file_id)
        .is_some_and(|path| constants::is_rust_file(&path))
}

/// The token at `offset`, preferring names over punctuation and anything over whitespace
/// when the offset is between two tokens.
pub fn token_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    match root.token_at_offset(offset) {
        TokenAtOffset::None => None,
        TokenAtOffset::Single(token) => Some(token),
        TokenAtOffset::Between(left, right) => {
            Some(if token_priority(&left) > token_priority(&right) {
                left
            } else {
                right
            })
        }
    }
}

fn token_priority(token: &SyntaxToken) -> u8 {
    match SyntaxKind::from_raw(token.kind()) {
        Some(SyntaxKind::IDENTIFIER | SyntaxKind::QUOTE_IDENTIFIER) => 4,
        Some(SyntaxKind::SELF | SyntaxKind::CSELF | SyntaxKind::SUPER | SyntaxKind::CRATE) => 3,
        Some(SyntaxKind::WHITE_SPACE) => 0,
        _ if RS_COMMENTS.contains(token.kind()) => 1,
        _ => 2,
    }
}

/// The token at `position` in a Rust file.
pub fn token_at_position(db: &RoverDb, position: FilePosition) -> Option<SyntaxToken> {
    token_at(&rust_root(db, position.file_id)?, position.offset)
}

/// The innermost reference containing `token`.
pub fn reference_at(db: &RoverDb, token: &SyntaxToken) -> Option<Box<dyn RsReference>> {
    let offset = token.text_range().start();
    token.parent_ancestors().find_map(|node| {
        let element = PsiNode::new(RsNode::from(node));
        let reference = reference_of(db, &element)?;
        let range = reference
            .range_in_element(db)
            .checked_add(element.text_range().start())?;
        range.contains_inclusive(offset).then_some(reference)
    })
}

/// The absolute range of a reference in the tree of its element.
pub fn reference_range(db: &RoverDb, reference: &dyn RsReference) -> Option<TextRange> {
    let element = reference.element();
    reference
        .range_in_element(db)
        .checked_add(element.psi().text_range().start())
}

/// The named element `token` is the name of.
pub fn declaration_at(db: &RoverDb, token: &SyntaxToken) -> Option<AnyRsElement> {
    if let Some(element) = RsTargetElementEvaluator.get_named_element(db, token) {
        return Some(element);
    }
    let parent = PsiNode::new(RsNode::from(token.parent()?));
    AnyRsNamedElement::from_psi_node(parent.clone())?;
    let identifier = name_identifier(db, &parent)?;
    (identifier == *token)
        .then(|| AnyRsElement::from_psi_node(parent))
        .flatten()
}

/// The elements the token at `position` refers to, or the element it declares.
pub fn target_elements(db: &RoverDb, position: FilePosition) -> Vec<AnyRsElement> {
    let Some(token) = token_at_position(db, position) else {
        return Vec::new();
    };
    if let Some(capture) = RsFormatCaptureReference::at_offset(db, &token, position.offset) {
        return capture.multi_resolve(db);
    }
    if let Some(reference) = reference_at(db, &token) {
        let flags = RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED;
        if let Some(element) =
            RsTargetElementEvaluator.get_element_by_reference(db, reference.as_ref(), flags)
        {
            return vec![element];
        }
        let resolved = reference.multi_resolve(db);
        if !resolved.is_empty() {
            return resolved;
        }
    }
    declaration_at(db, &token).into_iter().collect()
}

/// The name of an element, if it has one.
pub fn element_name(db: &RoverDb, element: &AnyRsElement) -> Option<String> {
    AnyRsNamedElement::from_psi_node(element.psi())
        .and_then(|named| named.name(db))
        .map(|name| name.to_string())
}

/// Where navigating to `element` leads: its name, or the macro call it is expanded from.
pub fn navigation_target(db: &RoverDb, element: &AnyRsElement) -> Option<NavigationTarget> {
    let psi = element.psi();
    let (file_id, full_range, focus_range) = match psi.find_navigation_target_if_macro_expansion(db)
    {
        Some(SyntaxElement::Node(node)) => (node.file_id()?, node.text_range(), None),
        Some(SyntaxElement::Token(token)) => (
            token.file_id()?,
            token.text_range(),
            Some(token.text_range()),
        ),
        None => (
            psi.file_id()?,
            psi.text_range(),
            name_identifier(db, &psi).map(|identifier| identifier.text_range()),
        ),
    };
    let presentation = get_presentation(db, element);
    let name = element_name(db, element)
        .or(presentation.presentable_text)
        .unwrap_or_default();
    let mut target = NavigationTarget::new(file_id, full_range, name);
    target.focus_range = focus_range;
    target.kind = presentation.icon.map(|icon| icon.kind);
    target.container_name = presentation.location_string.map(Into::into);
    target.element = Some(psi.node_key());
    Some(target)
}
