//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/CustomAttributes.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::crate_::Crate;
use crate::psi::element::PsiNode;
use crate::psi::rs_file::RsFile;

/// `#![register_attr()]` and `#![register_tool()]` crate-root attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomAttributes {
    pub custom_attrs: FxHashSet<SmolStr>,
    pub custom_tools: FxHashSet<SmolStr>,
}

impl CustomAttributes {
    pub fn new(
        custom_attrs: FxHashSet<SmolStr>,
        custom_tools: FxHashSet<SmolStr>,
    ) -> CustomAttributes {
        CustomAttributes {
            custom_attrs,
            custom_tools,
        }
    }

    pub fn empty() -> CustomAttributes {
        CustomAttributes::default()
    }

    /// The custom attributes of `crate_`, cached until the next Rust structure change of the
    /// crate.
    pub fn from_crate(db: &RoverDb, crate_: &dyn Crate) -> Arc<CustomAttributes> {
        todo!()
    }

    fn do_get_from_crate(db: &RoverDb, crate_: &dyn Crate) -> CustomAttributes {
        todo!()
    }

    fn from_root_module(db: &RoverDb, root_mod: &RsFile, crate_: &dyn Crate) -> CustomAttributes {
        todo!()
    }

    fn collect_meta_item_arg_names(
        db: &RoverDb,
        meta: &PsiNode<RsMetaItem>,
        collector: impl FnMut(SmolStr),
    ) {
        todo!()
    }
}
