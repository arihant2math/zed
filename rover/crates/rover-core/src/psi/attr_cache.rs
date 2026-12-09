//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/AttrCache.kt

use std::cell::RefCell;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxHashMap;

use crate::crate_::CrateRef;
use crate::psi::element::PsiNode;
use crate::psi::ext::RsAttrProcMacroOwner;

/// A simple single-thread cache used for caching of attribute macros during per-file operations
/// like highlighting.
pub enum AttrCache {
    NoCache,
    HashMapCache(HashMapCache),
}

impl AttrCache {
    pub fn cached_get_proc_macro_attribute(
        &self,
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
    ) -> Option<PsiNode<RsMetaItem>> {
        match self {
            AttrCache::NoCache => todo!(),
            AttrCache::HashMapCache(cache) => cache.cached_get_proc_macro_attribute(db, owner),
        }
    }
}

pub struct HashMapCache {
    crate_: Option<CrateRef>,
    cache: RefCell<FxHashMap<NodeKey, Option<PsiNode<RsMetaItem>>>>,
}

impl HashMapCache {
    pub fn new(crate_: Option<CrateRef>) -> HashMapCache {
        HashMapCache {
            crate_,
            cache: RefCell::default(),
        }
    }

    pub fn cached_get_proc_macro_attribute(
        &self,
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
    ) -> Option<PsiNode<RsMetaItem>> {
        todo!()
    }
}
