//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddMainFnFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::rs_file::RsFile;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Adds `fn main() { }` to the end of a file and puts the caret into its body.
#[derive(Debug, Clone)]
pub struct AddMainFnFix {
    file: RsFile,
}

impl AddMainFnFix {
    pub fn new(file: RsFile) -> AddMainFnFix {
        AddMainFnFix { file }
    }
}

impl LocalQuickFix for AddMainFnFix {
    fn name(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.fn.main", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }
}
