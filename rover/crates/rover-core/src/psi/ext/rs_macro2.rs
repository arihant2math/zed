//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacro2.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMacro2, RsMacroBody};
use rover_syntax::literal::MacroBraces;
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxHashMap;

use crate::psi::element::{PsiElement, PsiNode, RsNode};
use crate::psi::ext::rs_macro::{has_rustc_builtin_macro_psi, has_rustc_builtin_macro_stub};
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsMacroDefinitionBase, RsMacroDefinitionBaseRsDocAndAttributeOwnerExt,
    RsModificationTrackerOwner, StubbedAttributeProperty,
};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::stubs::stub_implementations::RsMacro2Stub;

impl RsModificationTrackerOwner for PsiNode<RsMacro2> {
    /// A node whose syntax tree is not loaded has not been modified since its file was
    /// parsed, so its counter is at zero.
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        let Some(syntax) = self.loaded_syntax(db) else {
            return Arc::default();
        };
        let trackers = syntax
            .tree_root()
            .user_data()
            .get_or_insert_with(&MODIFICATION_TRACKERS, Default::default);
        trackers.lock().entry(self.node_key()).or_default().clone()
    }

    /// Increments the local counter and forces the Rust structure modification tracker to be
    /// incremented as well.
    fn inc_modification_count(&self, db: &RoverDb, _element: &PsiNode<RsNode>) -> bool {
        self.modification_tracker(db).increment();
        false
    }
}

type ModificationTrackers = Mutex<FxHashMap<NodeKey, Arc<AtomicModificationCounter>>>;

static MODIFICATION_TRACKERS: Key<ModificationTrackers> = Key::new("RsMacro2.modificationTracker");

const MACRO_BODY_STUBBED: CacheNs = CacheNs::new("RsMacro2.macroBodyStubbed");
const MACRO_BODY_HASH: CacheNs = CacheNs::new("RsMacro2.bodyHash");

impl RsMacroDefinitionBase for PsiNode<RsMacro2> {
    fn macro_body_stubbed(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        let tracker = self.modification_tracker(db);
        let key =
            CacheKey::new(MACRO_BODY_STUBBED, self.node_key()).with_discriminator(tracker.get());
        db.cached(key, Deps::NONE, || {
            let text = match self.green_stub(db) {
                Some(stub) => stub.macro_body.to_string(),
                None => self.prepare_macro_body(db),
            };
            RsPsiFactory::new()
                .create_macro_body(&text)
                .map(PsiNode::new)
        })
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        if let Some(stub) = self.green_stub(db) {
            return Some(stub.body_hash);
        }
        let tracker = self.modification_tracker(db);
        let key = CacheKey::new(MACRO_BODY_HASH, self.node_key()).with_discriminator(tracker.get());
        Some(db.cached(key, Deps::NONE, || {
            HashCode::compute(&self.prepare_macro_body(db))
        }))
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        MACRO2_HAS_RUSTC_BUILTIN_MACRO_PROP.get_by_psi(db, self)
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        match self.green_stub(db) {
            Some(stub) => stub.preferred_braces,
            None => self.guess_preferred_braces(db),
        }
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
        let macro_ = self.syntax_node(db);
        match (
            macro_.macro_pattern_contents(),
            macro_.macro_expansion_contents(),
        ) {
            (Some(pattern), Some(expansion)) => format!(
                "{{({}) => {{{}}}}}",
                pattern.syntax().text(),
                expansion.syntax().text()
            ),
            _ => {
                let cases: String = macro_
                    .macro_case_list()
                    .map(|case| case.syntax().text())
                    .collect();
                format!("{{{cases}}}")
            }
        }
    }
}
