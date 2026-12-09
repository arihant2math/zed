//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/DeriveCopyFix.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::{PsiElementExt, RsElementExt, RsEnumItemExt, RsFieldsOwnerExt};
use rover_core::resolve::ImplLookup;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPathExpr};

use crate::fixes::derive_traits_fix::DeriveTraitsFix;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Derives `Copy`, and `Clone` if it is not implemented, for the type of a moved value.
#[derive(Debug, Clone)]
pub struct DeriveCopyFix {
    element: PsiNode<RsPathExpr>,
}

impl DeriveCopyFix {
    fn new(element: PsiNode<RsPathExpr>) -> DeriveCopyFix {
        DeriveCopyFix { element }
    }

    /// The fix for `element` if it is a path to a value of a workspace struct or enum whose
    /// fields are all `Copy`.
    pub fn create_if_compatible(db: &RoverDb, element: &AnyRsElement) -> Option<DeriveCopyFix> {
        let path_expr = element.cast::<PsiNode<RsPathExpr>>()?;
        let ty = path_expr.cast::<RsExpr>()?.type_(db);
        let TyKind::Adt(adt) = ty.kind() else {
            return None;
        };
        let item = &adt.item;
        if item.containing_crate(db).origin() != PackageOrigin::Workspace {
            return None;
        }

        let impl_lookup = ImplLookup::relative_to(db, element);

        match item {
            AnyRsStructOrEnumItemElement::StructItem(item) => {
                let field_types = item.field_types(db);
                if field_types
                    .iter()
                    .any(|it| it.is_moves_by_default(&impl_lookup))
                {
                    return None;
                }
            }
            AnyRsStructOrEnumItemElement::EnumItem(item) => {
                for variant in item.variants(db) {
                    if variant
                        .field_types(db)
                        .iter()
                        .any(|it| it.is_moves_by_default(&impl_lookup))
                    {
                        return None;
                    }
                }
            }
        }

        Some(DeriveCopyFix::new(path_expr))
    }
}

impl RsQuickFixBase for DeriveCopyFix {
    type Element = PsiNode<RsPathExpr>;

    fn element(&self) -> &PsiNode<RsPathExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.derive.copy.trait", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPathExpr>) {
        let db = ctx.db;
        let Some(expr) = element.cast::<RsExpr>() else {
            return;
        };
        let ty = expr.type_(db);
        let TyKind::Adt(adt) = ty.kind() else {
            return;
        };
        let item = adt.item.find_preview_copy_if_needed(db);

        let impl_lookup = ImplLookup::relative_to(db, &item);
        let is_clone_implemented = impl_lookup.is_clone(&ty).is_true();

        let traits = if is_clone_implemented {
            "Copy"
        } else {
            "Clone, Copy"
        };
        DeriveTraitsFix::invoke(ctx, &item, traits);
    }
}
