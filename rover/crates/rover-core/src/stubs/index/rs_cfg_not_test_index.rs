//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsCfgNotTestIndex.kt

use std::hash::{Hash, Hasher};

use rover_cargo::project::workspace::Package;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_db::index::GlobalSearchScope;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHasher;
use smol_str::SmolStr;

use crate::lang_core::rs_psi_pattern::RsPsiPattern;
use crate::psi::element::PsiNode;
use crate::psi::ext::{PsiElementExt, RsMetaItemRsMetaItemPsiOrStubExt};
use crate::stubs::index::get_elements;
use crate::stubs::stub_implementations::RsStubNode;
use crate::stubs::stub_indexing::{self, RS_CFG_NOT_TEST_INDEX, RS_CFG_NOT_TEST_INDEX_KEY};

const HAS_CFG_NOT_TEST: CacheNs = CacheNs::new("RsCfgNotTestIndex.hasCfgNotTest");

/// An index for `test` cfg options in any negative context like `#[cfg(not(test))]` or
/// `#[cfg(not(and(or(test, ...), ...)))]`.
pub struct RsCfgNotTestIndex;

impl RsCfgNotTestIndex {
    /// Whether the package contains `#[cfg(not(test))]`.
    pub fn has_cfg_not_test(db: &RoverDb, pkg: &Package) -> bool {
        if db.is_dumb_mode() {
            return false;
        }
        let mut hasher = FxHasher::default();
        pkg.hash(&mut hasher);
        let key = CacheKey::project(HAS_CFG_NOT_TEST).with_discriminator(hasher.finish());
        db.cached(key, Deps::RUST_STRUCTURE, || {
            let content_root = pkg.content_root();
            !get_elements(
                db,
                &RS_CFG_NOT_TEST_INDEX,
                &SmolStr::new_static(RS_CFG_NOT_TEST_INDEX_KEY),
                &GlobalSearchScope::All,
            )
            .into_iter()
            .all(|meta| {
                !meta
                    .file_id()
                    .and_then(|file_id| db.file_path(file_id))
                    .is_some_and(|path| path.starts_with(&content_root))
            })
        })
    }

    pub fn is_cfg_not_test(db: &RoverDb, psi: &PsiNode<RsMetaItem>) -> bool {
        if let Some(stub) = psi.stub(db)
            && let Some(node) = RsStubNode::new(stub.tree(), stub.id())
        {
            return stub_indexing::is_cfg_not_test(node);
        }
        is_cfg_not_test_in_tree(db, psi)
    }
}

fn is_cfg_not_test_in_tree(db: &RoverDb, psi: &PsiNode<RsMetaItem>) -> bool {
    if psi.name(db).as_deref() != Some("test") {
        return false;
    }
    let Some(parent) = psi
        .stub_parent(db)
        .filter(|parent| parent.kind() == SyntaxKind::META_ITEM_ARGS)
    else {
        return false;
    };
    let Some(not) = parent.stub_ancestors(db).find(|it| {
        it.cast::<RsMetaItem>()
            .is_some_and(|meta| meta.name(db).as_deref() == Some("not"))
    }) else {
        return false;
    };
    let any_cfg_condition = RsPsiPattern::any_cfg_condition();
    not.stub_ancestors(db).any(|it| {
        it.kind() == SyntaxKind::META_ITEM
            && any_cfg_condition.accepts(&SyntaxElement::Node(it.syntax(db)))
    })
}
