//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsEdition2018KeywordsAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

const EDITION_2018_RESERVED_NAMES: &[&str] = &["async", "await", "try"];

/// Highlights the keywords introduced in edition 2018 and reports their use as names in
/// edition 2018 and as keywords in edition 2015.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsEdition2018KeywordsAnnotator;

impl RsEdition2018KeywordsAnnotator {
    /// Whether `element` is a keyword of edition 2018 (or an identifier reserved as such) outside
    /// of `use` items and attribute arguments.
    pub fn is_edition2018_keyword(element: &SyntaxElement) -> bool {
        todo!()
    }

    /// Whether `element` is the name identifier of its parent, or the reference name of a
    /// reference.
    pub fn is_name_identifier(db: &RoverDb, element: &SyntaxElement) -> bool {
        todo!()
    }
}

impl AnnotatorBase for RsEdition2018KeywordsAnnotator {
    const NAME: &'static str = "RsEdition2018KeywordsAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
