//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveReprValueFix.kt

use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::rs_quick_fix_base::delegate_rs_quick_fix;

/// Removes a value of a `repr` attribute.
#[derive(Debug, Clone)]
pub struct RemoveReprValueFix(RemoveElementFix);

impl RemoveReprValueFix {
    pub fn new(meta_item: SyntaxElement) -> RemoveReprValueFix {
        RemoveReprValueFix(RemoveElementFix::with_element_text(meta_item))
    }
}

delegate_rs_quick_fix!(RemoveReprValueFix => 0: RemoveElementFix);
