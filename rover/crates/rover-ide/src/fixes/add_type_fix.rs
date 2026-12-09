//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddTypeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds a type ascription `: Type` after an element and lets the user edit the type.
#[derive(Debug, Clone)]
pub struct AddTypeFix {
    anchor: SyntaxElement,
    type_text: String,
}

impl AddTypeFix {
    pub fn new(db: &RoverDb, anchor: SyntaxElement, ty: &Ty) -> AddTypeFix {
        AddTypeFix {
            anchor,
            type_text: ty.render_insertion_safe_default(db),
        }
    }
}

impl RsQuickFixBase for AddTypeFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.anchor
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.type", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.type", &[&self.type_text])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        todo!()
    }
}
