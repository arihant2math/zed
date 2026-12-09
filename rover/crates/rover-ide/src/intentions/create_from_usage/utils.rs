//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/utils.kt

use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiNode};
use rover_core::psi::ext::RsElementExt;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;

/// The visibility an item created in `target` needs to be accessible from `source`.
pub fn get_visibility(db: &RoverDb, target: &AnyRsMod, source: &AnyRsMod) -> &'static str {
    if source.containing_crate(db) != target.containing_crate(db) {
        "pub "
    } else if source != target {
        "pub(crate) "
    } else {
        ""
    }
}

fn get_writable_path_target(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
    todo!()
}

/// ```text
/// foo::bar
/// ~~~~~~~~ path
/// ~~~ returning mod
/// ```
pub fn get_writable_path_mod(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsMod> {
    todo!()
}

/// Finds either a module, or an ADT which qualifies the passed path.
pub fn get_target_item_for_function_call(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
) -> Option<AnyRsElement> {
    todo!()
}
