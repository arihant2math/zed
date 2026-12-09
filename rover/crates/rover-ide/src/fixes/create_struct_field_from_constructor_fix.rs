//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/CreateStructFieldFromConstructorFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlockFields, RsStructItem, RsStructLiteralField};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds a field used in a struct literal to the declaration of the struct.
#[derive(Debug, Clone)]
pub struct CreateStructFieldFromConstructorFix {
    struct_: PsiNode<RsStructItem>,
    field_name: String,
    field_type: Ty,
}

impl CreateStructFieldFromConstructorFix {
    fn new(
        struct_: PsiNode<RsStructItem>,
        field_name: String,
        field_type: Ty,
    ) -> CreateStructFieldFromConstructorFix {
        CreateStructFieldFromConstructorFix {
            struct_,
            field_name,
            field_type,
        }
    }

    /// The fix for `field` if its type can be written down and it belongs to a literal of a
    /// named struct with block fields or without fields.
    pub fn try_create(
        db: &RoverDb,
        field: &PsiNode<RsStructLiteralField>,
    ) -> Option<CreateStructFieldFromConstructorFix> {
        todo!()
    }

    /// `{ name: type }`, the field public if `pub_`.
    fn create_block_fields(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        pub_: bool,
        name: &str,
        type_: &Ty,
    ) -> RsBlockFields {
        todo!()
    }

    /// The struct the literal `field` belongs to is a literal of.
    fn resolve_to_struct_item(
        db: &RoverDb,
        field: &PsiNode<RsStructLiteralField>,
    ) -> Option<PsiNode<RsStructItem>> {
        todo!()
    }

    /// Whether `ty` contains no unknown, inferred, anonymous, projection or type parameter
    /// types and no lifetimes other than `'static`.
    fn can_use(ty: &Ty) -> bool {
        todo!()
    }
}

impl RsQuickFixBase for CreateStructFieldFromConstructorFix {
    type Element = PsiNode<RsStructItem>;

    fn element(&self) -> &PsiNode<RsStructItem> {
        &self.struct_
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.create.field", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStructItem>) {
        todo!()
    }
}
