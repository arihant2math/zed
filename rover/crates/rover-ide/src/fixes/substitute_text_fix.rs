//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/SubstituteTextFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEdit;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::{ActionContext, find_element_at};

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
        let root = file.syntax(db);
        let element = SyntaxElement::Token(find_element_at(&root, range.start())?);
        Some(SubstituteTextFix {
            fix_name,
            element,
            file_id: root.file_id()?,
            range,
            substitution,
        })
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
        let file_id = element.file_id().unwrap_or(self.file_id);
        let edit = match &self.substitution {
            Some(text) => TextEdit::replace(self.range, text.clone()),
            None => TextEdit::delete(self.range),
        };
        if let Err(error) = ctx.transaction.add_file_edit(file_id, edit) {
            tracing::error!("cannot substitute text: {error}");
        }
    }
}
