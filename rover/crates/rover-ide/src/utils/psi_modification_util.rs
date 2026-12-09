//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/PsiModificationUtil.kt

use rover_cargo::project::model::CargoProjectServiceExt;
use rover_core::macros::{
    RsExpandedElementPsiElementExt, map_range_from_expansion_to_call_body_strict,
};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rover_syntax::red::SyntaxElement;

pub struct PsiModificationUtil;

impl PsiModificationUtil {
    pub fn can_replace_all(db: &RoverDb, elements: &[SyntaxElement]) -> bool {
        elements
            .iter()
            .all(|element| PsiModificationUtil::can_replace(db, element))
    }

    /// Whether `element` can be replaced: either it is writeable itself, or it is expanded from
    /// a writeable macro call and its range maps to the body of that call.
    pub fn can_replace(db: &RoverDb, element: &SyntaxElement) -> bool {
        let Some(anchor) = anchor(element) else {
            return PsiModificationUtil::is_writeable_regardless_macros(db, element);
        };
        match anchor.find_macro_call_expanded_from(db) {
            None => PsiModificationUtil::is_writeable_regardless_macros(db, element),
            Some(macro_call) => {
                let source_range =
                    map_range_from_expansion_to_call_body_strict(db, &anchor, element.text_range());
                source_range.is_some()
                    && PsiModificationUtil::is_writeable_regardless_macros(
                        db,
                        &macro_call.syntax(db).into(),
                    )
            }
        }
    }

    /// Whether `element`, which must not be expanded from a macro, belongs to a writeable file of
    /// the project that is not generated.
    pub fn is_writeable_regardless_macros(db: &RoverDb, element: &SyntaxElement) -> bool {
        debug_assert!(
            !anchor(element).is_some_and(|anchor| anchor.is_expanded_from_macro(db)),
            "the element is expanded from a macro"
        );

        let Some(file_id) = element.file_id() else {
            return true;
        };
        if db.source_root(file_id) != SourceRootKind::Workspace {
            return false;
        }
        let Some(path) = db.file_path(file_id) else {
            return true;
        };
        let is_generated = db
            .cargo_projects()
            .is_some_and(|projects| projects.is_generated_file(&path));
        !is_generated
    }
}

/// The node `element` is, or the parent of the token `element` is.
fn anchor(element: &SyntaxElement) -> Option<PsiNode<RsNode>> {
    let node = match element {
        SyntaxElement::Node(node) => node.clone(),
        SyntaxElement::Token(token) => token.parent()?,
    };
    Some(PsiNode::new(RsNode::from(node)))
}
