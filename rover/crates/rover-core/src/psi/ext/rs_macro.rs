//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacro.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::generated::nodes::{RsMacro, RsMacroBody, RsMetaItem};
use rover_syntax::literal::MacroBraces;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxToken;
use rustc_hash::FxHashMap;

use crate::psi::element::{PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    PsiElementPsiNodeExt, QueryAttributes, RsDocAndAttributeOwnerExt, RsMacroDefinitionBase,
    RsMacroDefinitionBaseRsDocAndAttributeOwnerExt, RsModificationTrackerOwner,
    StubbedAttributeProperty,
};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::stubs::stub_implementations::{RsMacroStub, RsStubNode};

impl RsModificationTrackerOwner for PsiNode<RsMacro> {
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

static MODIFICATION_TRACKERS: Key<ModificationTrackers> = Key::new("RsMacro.modificationTracker");

const MACRO_BODY_STUBBED: CacheNs = CacheNs::new("RsMacro.macroBodyStubbed");
const MACRO_BODY_HASH_KEY: CacheNs = CacheNs::new("MACRO_BODY_HASH_KEY");

impl RsMacroDefinitionBase for PsiNode<RsMacro> {
    fn macro_body_stubbed(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        let Some(stub) = self.green_stub(db) else {
            return self.macro_body(db);
        };
        let text = stub.macro_body.clone()?;
        let tracker = self.modification_tracker(db);
        let key =
            CacheKey::new(MACRO_BODY_STUBBED, self.node_key()).with_discriminator(tracker.get());
        db.cached(key, Deps::NONE, || {
            RsPsiFactory::new()
                .create_macro_body(&text)
                .map(PsiNode::new)
        })
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        if let Some(stub) = self.green_stub(db) {
            return stub.body_hash;
        }
        let tracker = self.modification_tracker(db);
        let key =
            CacheKey::new(MACRO_BODY_HASH_KEY, self.node_key()).with_discriminator(tracker.get());
        db.cached(key, Deps::NONE, || {
            let body = self.macro_body(db)?.text(db);
            Some(HashCode::compute(&body))
        })
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        HAS_RUSTC_BUILTIN_MACRO_PROP.get_by_psi(db, self)
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        match self.green_stub(db) {
            Some(stub) => stub.preferred_braces,
            None => self.guess_preferred_braces(db),
        }
    }
}

pub trait RsMacroExt {
    /// The `macro_rules` identifier of `macro_rules! foo {}`.
    fn macro_rules(&self, db: &RoverDb) -> SyntaxToken;

    fn macro_body(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>>;

    /// Whether the macro has the `#[macro_export]` attribute.
    fn has_macro_export(&self, db: &RoverDb) -> bool;

    /// Whether the macro has the `#[rustc_doc_only_macro]` attribute.
    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool;
}

impl RsMacroExt for PsiNode<RsMacro> {
    fn macro_rules(&self, db: &RoverDb) -> SyntaxToken {
        self.syntax_node(db)
            .identifier()
            .expect("invariant: the grammar guarantees the `macro_rules` identifier")
    }

    fn macro_body(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        self.child_of_type(db)
    }

    fn has_macro_export(&self, db: &RoverDb) -> bool {
        HAS_MACRO_EXPORT_PROP.get_by_psi(db, self)
    }

    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool {
        self.query_attributes(db).is_rustc_doc_only_macro(db)
    }
}

pub static HAS_MACRO_EXPORT_PROP: StubbedAttributeProperty<RsMacro> = StubbedAttributeProperty::new(
    has_macro_export_psi,
    has_macro_export_stub,
    RsMacroStub::may_have_macro_export,
);

pub static HAS_MACRO_EXPORT_LOCAL_INNER_MACROS_PROP: StubbedAttributeProperty<RsMacro> =
    StubbedAttributeProperty::new(
        has_macro_export_local_inner_macros_psi,
        has_macro_export_local_inner_macros_stub,
        RsMacroStub::may_have_macro_export_local_inner_macros,
    );

pub static HAS_RUSTC_BUILTIN_MACRO_PROP: StubbedAttributeProperty<RsMacro> =
    StubbedAttributeProperty::new(
        has_rustc_builtin_macro_psi,
        has_rustc_builtin_macro_stub,
        RsMacroStub::may_have_rustc_builtin_macro,
    );

fn has_macro_export_psi(db: &RoverDb, attrs: &QueryAttributes<PsiNode<RsMetaItem>>) -> bool {
    attrs.has_macro_export(db)
}

fn has_macro_export_stub(db: &RoverDb, attrs: &QueryAttributes<RsStubNode<'_>>) -> bool {
    attrs.has_macro_export(db)
}

fn has_macro_export_local_inner_macros_psi(
    db: &RoverDb,
    attrs: &QueryAttributes<PsiNode<RsMetaItem>>,
) -> bool {
    attrs.has_macro_export_local_inner_macros(db)
}

fn has_macro_export_local_inner_macros_stub(
    db: &RoverDb,
    attrs: &QueryAttributes<RsStubNode<'_>>,
) -> bool {
    attrs.has_macro_export_local_inner_macros(db)
}

pub(crate) fn has_rustc_builtin_macro_psi(
    db: &RoverDb,
    attrs: &QueryAttributes<PsiNode<RsMetaItem>>,
) -> bool {
    attrs.has_rustc_builtin_macro(db)
}

pub(crate) fn has_rustc_builtin_macro_stub(
    db: &RoverDb,
    attrs: &QueryAttributes<RsStubNode<'_>>,
) -> bool {
    attrs.has_rustc_builtin_macro(db)
}

pub trait RsMacroQueryAttributesExt {
    /// `#[macro_export]`
    fn has_macro_export(&self, db: &RoverDb) -> bool;

    /// `#[macro_export(local_inner_macros)]`
    fn has_macro_export_local_inner_macros(&self, db: &RoverDb) -> bool;

    /// `#[rustc_builtin_macro]`
    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool;

    /// `#[rustc_doc_only_macro]`
    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool;
}

impl<T: RsMetaItemPsiOrStub + Clone> RsMacroQueryAttributesExt for QueryAttributes<T> {
    fn has_macro_export(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "macro_export")
    }

    fn has_macro_export_local_inner_macros(&self, db: &RoverDb) -> bool {
        self.has_attribute_with_arg(db, "macro_export", "local_inner_macros")
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "rustc_builtin_macro")
    }

    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "rustc_doc_only_macro")
    }
}
