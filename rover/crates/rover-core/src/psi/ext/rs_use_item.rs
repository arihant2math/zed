//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsUseItem.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsUseItem;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsVisibility, RsVisible, StubbedAttributeProperty};
use crate::stubs::stub_implementations::RsUseItemStub;

pub static HAS_PRELUDE_IMPORT_PROP: StubbedAttributeProperty<RsUseItem> =
    StubbedAttributeProperty::new(
        |db, attrs| attrs.has_attribute(db, "prelude_import"),
        |db, attrs| attrs.has_attribute(db, "prelude_import"),
        RsUseItemStub::may_have_prelude_import,
    );

pub trait RsUseItemExt {
    /// Whether the use item is not private.
    fn is_reexport(&self, db: &RoverDb) -> bool;
}

impl RsUseItemExt for PsiNode<RsUseItem> {
    fn is_reexport(&self, db: &RoverDb) -> bool {
        self.visibility(db) != RsVisibility::Private
    }
}
