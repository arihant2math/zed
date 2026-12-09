//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveStructLiteralFieldFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructLiteralField;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a field of a struct literal with the comma next to it.
#[derive(Debug, Clone)]
pub struct RemoveStructLiteralFieldFix {
    field: PsiNode<RsStructLiteralField>,
    removing_field_name: String,
}

impl RemoveStructLiteralFieldFix {
    pub fn new(
        field: PsiNode<RsStructLiteralField>,
        removing_field_name: String,
    ) -> RemoveStructLiteralFieldFix {
        RemoveStructLiteralFieldFix {
            field,
            removing_field_name,
        }
    }

    /// The fix named after the text of `field` in backticks.
    pub fn with_field_text(
        db: &RoverDb,
        field: PsiNode<RsStructLiteralField>,
    ) -> RemoveStructLiteralFieldFix {
        let removing_field_name = format!("`{}`", field.text(db));
        RemoveStructLiteralFieldFix::new(field, removing_field_name)
    }
}

impl RsQuickFixBase for RemoveStructLiteralFieldFix {
    type Element = PsiNode<RsStructLiteralField>;

    fn element(&self) -> &PsiNode<RsStructLiteralField> {
        &self.field
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.struct.literal.field", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove2", &[&self.removing_field_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStructLiteralField>) {
        todo!()
    }
}
