//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/RsImplementationTextSelectioner.kt

use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPat;

/// Selects the part of the text of an element that is shown in the implementation preview.
pub trait ImplementationTextSelectioner {
    fn text_end_offset(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> TextSize;

    fn text_start_offset(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> TextSize;
}

pub struct RsImplementationTextSelectioner;

impl ImplementationTextSelectioner for RsImplementationTextSelectioner {
    fn text_end_offset(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> TextSize {
        definition_root(db, element).text_range().end()
    }

    fn text_start_offset(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> TextSize {
        definition_root(db, element).text_range().start()
    }
}

fn definition_root(db: &RoverDb, element: &PsiNode<RsNode>) -> PsiNode<RsNode> {
    let mut element = element.clone();
    while element.kind() == SyntaxKind::PAT_BINDING || RsPat::can_cast(element.raw_kind()) {
        match element.parent(db) {
            Some(parent) => element = parent,
            None => break,
        }
    }
    element
}
