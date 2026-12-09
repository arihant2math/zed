//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsModulesIndex.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModDeclItem;

use crate::psi::element::PsiNode;
use crate::psi::rs_file::RsFile;

/// `mod foo;` declarations by the lowercase name of the file they may refer to.
pub struct RsModulesIndex;

impl RsModulesIndex {
    /// The `mod` declarations that resolve to `mod_`. If several are found, those that are valid
    /// project members are preferred.
    pub fn get_declarations_for(db: &RoverDb, mod_: &RsFile) -> Vec<PsiNode<RsModDeclItem>> {
        todo!()
    }
}
