//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/CustomAttributes.kt

use std::sync::Arc;

use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_db::cache::{CacheNs, Deps};
use rover_syntax::generated::nodes::RsMetaItem;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::crate_::{Crate, crate_cache_key};
use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsDocAndAttributeOwner, RsDocAndAttributeOwnerCfgEvaluatorExt, RsMetaItemRsMetaItemPsiOrStubExt,
};
use crate::psi::rs_file::RsFile;
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::utils::evaluation::CfgEvaluator;

const CUSTOM_ATTRIBUTES_KEY: CacheNs = CacheNs::new("org.rust.lang.core.psi.CustomAttributes.KEY");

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
        let Some(key) = crate_cache_key(db, CUSTOM_ATTRIBUTES_KEY, crate_) else {
            return Arc::new(CustomAttributes::do_get_from_crate(db, crate_));
        };
        let deps = if crate_.origin() == PackageOrigin::Workspace {
            Deps::RUST_STRUCTURE
        } else {
            Deps::DEPS_STRUCTURE
        };
        db.cached(key, deps, || {
            Arc::new(CustomAttributes::do_get_from_crate(db, crate_))
        })
    }

    fn do_get_from_crate(db: &RoverDb, crate_: &dyn Crate) -> CustomAttributes {
        match crate_.root_mod(db) {
            Some(root_mod) => CustomAttributes::from_root_module(db, &root_mod, crate_),
            None => CustomAttributes::empty(),
        }
    }

    fn from_root_module(db: &RoverDb, root_mod: &RsFile, crate_: &dyn Crate) -> CustomAttributes {
        let mut attrs = FxHashSet::default();
        let mut tools = FxHashSet::default();
        let raw_meta_items = root_mod.psi_node().raw_meta_items(db);
        let meta_items = CfgEvaluator::for_crate(db, crate_).expand_cfg_attrs(db, raw_meta_items);
        for meta in &meta_items {
            match meta.name(db).as_deref() {
                Some("register_attr") => {
                    CustomAttributes::collect_meta_item_arg_names(db, meta, |name| {
                        attrs.insert(name);
                    });
                }
                Some("register_tool") => {
                    CustomAttributes::collect_meta_item_arg_names(db, meta, |name| {
                        tools.insert(name);
                    });
                }
                _ => {}
            }
        }
        CustomAttributes::new(attrs, tools)
    }

    fn collect_meta_item_arg_names(
        db: &RoverDb,
        meta: &PsiNode<RsMetaItem>,
        mut collector: impl FnMut(SmolStr),
    ) {
        for attr in meta.meta_item_args_list(db) {
            if let Some(name) = attr.name(db) {
                collector(name);
            }
        }
    }
}
