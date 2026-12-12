//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsModItem.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModItem;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsMod, PsiNode, RsElement};
use crate::psi::ext::{
    RsDocAndAttributeOwnerExt, RsMod, RsNamedElement, RsVisibilityRsVisibilityOwnerExt,
    StubbedAttributeProperty,
};
use crate::stubs::stub_implementations::RsModItemStub;

impl RsMod for PsiNode<RsModItem> {
    /// The containing module.
    fn super_(&self, db: &RoverDb) -> Option<AnyRsMod> {
        self.containing_mod(db)
    }

    fn mod_name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.name(db)
    }

    fn path_attribute(&self, db: &RoverDb) -> Option<String> {
        self.query_attributes(db)
            .lookup_string_value_for_key(db, "path")
    }

    /// Any inline nested module owns a directory.
    fn owns_directory(&self, _db: &RoverDb) -> bool {
        true
    }

    fn is_crate_root(&self, _db: &RoverDb) -> bool {
        false
    }
}

pub trait RsModItemExt {
    /// Whether the module has the `#[macro_use]` attribute.
    fn has_macro_use(&self, db: &RoverDb) -> bool;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsModItemExt for PsiNode<RsModItem> {
    fn has_macro_use(&self, db: &RoverDb) -> bool {
        MOD_ITEM_HAS_MACRO_USE_PROP.get_by_psi(db, self)
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        self.icon_with_visibility(db, flags, RsIcons::MODULE)
    }
}

pub static MOD_ITEM_HAS_MACRO_USE_PROP: StubbedAttributeProperty<RsModItem> =
    StubbedAttributeProperty::new(
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        RsModItemStub::may_have_macro_use,
    );
