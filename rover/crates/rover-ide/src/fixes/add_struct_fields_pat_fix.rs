//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddStructFieldsPatFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::{RsPatStruct, RsPatTupleStruct};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::struct_fields_expander::{expand_struct_fields, expand_tuple_struct_fields};

/// Adds the missing fields to a struct or tuple struct pattern.
#[derive(Debug, Clone)]
pub struct AddStructFieldsPatFix {
    element: PsiNode<RsNode>,
}

impl AddStructFieldsPatFix {
    pub fn new(element: PsiNode<RsNode>) -> AddStructFieldsPatFix {
        AddStructFieldsPatFix { element }
    }
}

impl RsQuickFixBase for AddStructFieldsPatFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.missing.fields", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let factory = RsPsiFactory::new();
        if let Some(pat_struct) = element.cast::<RsPatStruct>() {
            expand_struct_fields(ctx, &factory, &pat_struct);
        } else if let Some(pat_tuple) = element.cast::<RsPatTupleStruct>() {
            expand_tuple_struct_fields(ctx, &factory, &pat_tuple);
        }
    }
}
