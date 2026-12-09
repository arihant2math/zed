//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveAttrFix.kt

use rover_core::psi::ext::AnyRsAttr;
use rover_db::RoverDb;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::rs_quick_fix_base::delegate_rs_quick_fix;

/// Removes an attribute.
#[derive(Debug, Clone)]
pub struct RemoveAttrFix(RemoveElementFix);

impl RemoveAttrFix {
    /// The fix named "attribute `name`" after the name of the attribute.
    pub fn new(db: &RoverDb, attr: &AnyRsAttr) -> RemoveAttrFix {
        todo!()
    }
}

delegate_rs_quick_fix!(RemoveAttrFix => 0: RemoveElementFix);
