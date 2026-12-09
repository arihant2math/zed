//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/SubstituteTextFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `range` of a file with `substitution`, or deletes it if there is no substitution.
#[derive(Debug, Clone)]
pub struct SubstituteTextFix {
    fix_name: String,
    element: SyntaxElement,
    file_id: FileId,
    range: TextRange,
    substitution: Option<String>,
}

impl SubstituteTextFix {
    fn new(
        db: &RoverDb,
        fix_name: String,
        file: &RsFileBase,
        range: TextRange,
        substitution: Option<String>,
    ) -> Option<SubstituteTextFix> {
        todo!()
    }

    /// Deletes `range` of `file`; `None` if there is no element at the start of the range.
    pub fn delete(
        db: &RoverDb,
        fix_name: String,
        file: &RsFileBase,
        range: TextRange,
    ) -> Option<SubstituteTextFix> {
        SubstituteTextFix::new(db, fix_name, file, range, None)
    }

    /// Inserts `text` at `offset` of `file`; `None` if there is no element at the offset.
    pub fn insert(
        db: &RoverDb,
        fix_name: String,
        file: &RsFileBase,
        offset: TextSize,
        text: String,
    ) -> Option<SubstituteTextFix> {
        SubstituteTextFix::new(db, fix_name, file, TextRange::empty(offset), Some(text))
    }

    /// Replaces `range` of `file` with `text`; `None` if there is no element at the start of
    /// the range.
    pub fn replace(
        db: &RoverDb,
        fix_name: String,
        file: &RsFileBase,
        range: TextRange,
        text: String,
    ) -> Option<SubstituteTextFix> {
        SubstituteTextFix::new(db, fix_name, file, range, Some(text))
    }

    /// The default name of the fix.
    pub fn default_fix_name() -> String {
        RsBundle::message("intention.name.substitute", &[])
    }
}

impl RsQuickFixBase for SubstituteTextFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.substitute.one.text.to.another", &[])
    }

    fn text(&self) -> String {
        self.fix_name.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        todo!()
    }
}
