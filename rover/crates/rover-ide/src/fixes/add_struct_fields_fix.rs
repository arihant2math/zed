//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddStructFieldsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::RsStructLiteral;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::struct_fields_expander::add_missing_fields_to_struct_literal;

/// Adds the missing fields to a struct literal, with the fields of nested struct literals too
/// if `recursive`.
#[derive(Debug, Clone)]
pub struct AddStructFieldsFix {
    struct_body: PsiNode<RsStructLiteral>,
    recursive: bool,
}

impl AddStructFieldsFix {
    pub fn new(struct_body: PsiNode<RsStructLiteral>, recursive: bool) -> AddStructFieldsFix {
        AddStructFieldsFix {
            struct_body,
            recursive,
        }
    }
}

impl RsQuickFixBase for AddStructFieldsFix {
    type Element = PsiNode<RsStructLiteral>;

    fn element(&self) -> &PsiNode<RsStructLiteral> {
        &self.struct_body
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        if self.recursive {
            RsBundle::message("intention.name.recursively.add.missing.fields", &[])
        } else {
            RsBundle::message("intention.name.add.missing.fields", &[])
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStructLiteral>) {
        add_missing_fields_to_struct_literal(ctx, &RsPsiFactory::new(), element, self.recursive);
    }
}
