//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacro2.kt

use std::sync::Arc;

use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMacro2, RsMacroBody};
use rover_syntax::literal::MacroBraces;

use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::rs_macro::{has_rustc_builtin_macro_psi, has_rustc_builtin_macro_stub};
use crate::psi::ext::{
    RsMacroDefinitionBase, RsModificationTrackerOwner, StubbedAttributeProperty,
};
use crate::stubs::stub_implementations::RsMacro2Stub;

impl RsModificationTrackerOwner for PsiNode<RsMacro2> {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        todo!()
    }

    /// Increments the local counter and forces the Rust structure modification tracker to be
    /// incremented as well.
    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }
}

impl RsMacroDefinitionBase for PsiNode<RsMacro2> {
    fn macro_body_stubbed(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        todo!()
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        todo!()
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        MACRO2_HAS_RUSTC_BUILTIN_MACRO_PROP.get_by_psi(db, self)
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        todo!()
    }
}

pub static MACRO2_HAS_RUSTC_BUILTIN_MACRO_PROP: StubbedAttributeProperty<RsMacro2> =
    StubbedAttributeProperty::new(
        has_rustc_builtin_macro_psi,
        has_rustc_builtin_macro_stub,
        RsMacro2Stub::may_have_rustc_builtin_macro,
    );

pub trait RsMacro2Ext {
    /// The body of the macro in the `macro_rules!` syntax: `{(pattern) => {expansion}}` for a
    /// single-case macro, the cases in braces otherwise.
    fn prepare_macro_body(&self, db: &RoverDb) -> String;
}

impl RsMacro2Ext for PsiNode<RsMacro2> {
    fn prepare_macro_body(&self, db: &RoverDb) -> String {
        todo!()
    }
}
