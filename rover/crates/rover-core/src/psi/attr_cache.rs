//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/AttrCache.kt

use std::cell::RefCell;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxHashMap;

use crate::crate_::{Crate, CrateRef};
use crate::psi::element::PsiNode;
use crate::psi::ext::{RsAttrProcMacroOwner, RsDocAndAttributeOwnerExt};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::stubs::stub_implementations::RsStubPayload;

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
            AttrCache::NoCache => proc_macro_attribute(db, owner, None),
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
        let key = owner.node_key();
        if let Some(cached) = self.cache.borrow().get(&key) {
            return cached.clone();
        }
        let attr = proc_macro_attribute(db, owner, self.crate_.as_deref());
        self.cache.borrow_mut().insert(key, attr.clone());
        attr
    }
}

fn proc_macro_attribute(
    db: &RoverDb,
    owner: &impl RsAttrProcMacroOwner,
    explicit_crate: Option<&dyn Crate>,
) -> Option<PsiNode<RsMetaItem>> {
    let stub = owner.attribute_stub(db);
    let stub = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        .and_then(RsStubPayload::as_attribute_owner);
    ProcMacroAttribute::get_proc_macro_attribute(db, owner, stub, explicit_crate, false, false)
        .and_then(|attribute| attribute.attr().cloned())
}
