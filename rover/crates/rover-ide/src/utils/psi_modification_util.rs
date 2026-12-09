//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/PsiModificationUtil.kt

use rover_db::RoverDb;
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
        todo!()
    }

    /// Whether `element`, which must not be expanded from a macro, belongs to a writeable file of
    /// the project that is not generated.
    pub fn is_writeable_regardless_macros(db: &RoverDb, element: &SyntaxElement) -> bool {
        todo!()
    }
}
