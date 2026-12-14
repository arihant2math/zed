//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/AttrCache.kt

use std::cell::{OnceCell, RefCell};

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxHashMap;

use crate::crate_::{Crate, CrateRef};
use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::{AnyRsPossibleMacroCall, RsAttrProcMacroOwner, RsDocAndAttributeOwnerExt};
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

    /// The cache to use for the elements of the macro expansions met with this one: a cache
    /// that finds the attribute macros of the elements in their own crates, if this one
    /// caches.
    pub fn for_expansions(&self) -> &AttrCache {
        match self {
            AttrCache::HashMapCache(cache) if cache.crate_.is_some() => cache
                .expansions
                .get_or_init(|| Box::new(AttrCache::HashMapCache(HashMapCache::new(None)))),
            _ => self,
        }
    }

    /// The outermost macro call whose body or attribute holds `node`, if it was remembered
    /// with [`AttrCache::remember_outermost_macro_call`].
    pub(crate) fn outermost_macro_call(
        &self,
        node: &PsiNode<RsNode>,
    ) -> Option<Option<AnyRsPossibleMacroCall>> {
        match self {
            AttrCache::NoCache => None,
            AttrCache::HashMapCache(cache) => cache
                .outermost_macro_calls
                .borrow()
                .get(&node.node_key())
                .cloned(),
        }
    }

    pub(crate) fn remember_outermost_macro_call(
        &self,
        node: &PsiNode<RsNode>,
        call: Option<AnyRsPossibleMacroCall>,
    ) {
        if let AttrCache::HashMapCache(cache) = self {
            cache
                .outermost_macro_calls
                .borrow_mut()
                .insert(node.node_key(), call);
        }
    }
}

pub struct HashMapCache {
    crate_: Option<CrateRef>,
    cache: RefCell<FxHashMap<NodeKey, Option<PsiNode<RsMetaItem>>>>,
    /// The outermost macro call whose body or attribute holds each node.
    outermost_macro_calls: RefCell<FxHashMap<NodeKey, Option<AnyRsPossibleMacroCall>>>,
    /// See [`AttrCache::for_expansions`].
    expansions: OnceCell<Box<AttrCache>>,
}

impl HashMapCache {
    pub fn new(crate_: Option<CrateRef>) -> HashMapCache {
        HashMapCache {
            crate_,
            cache: RefCell::default(),
            outermost_macro_calls: RefCell::default(),
            expansions: OnceCell::new(),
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
