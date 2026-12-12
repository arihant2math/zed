//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/KnownItems.kt

use std::fmt;
use std::sync::{Arc, LazyLock};

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_base::mod_tracker::Revision;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::user_data::Key;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{CargoWorkspace, PackageOrigin};
use rover_cargo::util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsStructItem, RsTraitItem};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::macros::proc::ProcMacroApplicationService;
use crate::psi::element::{AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement};
use crate::psi::ext::{
    AnyRsMacroDefinitionBase, RsDocAndAttributeOwnerExt, RsElementExt, RsNamedElement,
};
use crate::resolve::indexes::rs_lang_item_index::RsLangItemIndex;
use crate::resolve::name_resolution::resolve_string_path;
use crate::types::extensions::ExtensionsRsNamedElementExt;
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, Mutability, Ty, TyKind, TyPointer, TyReference,
};

type KnownItemsSlot = Mutex<Option<(Revision, KnownItems)>>;

const KNOWN_ITEMS_KEY: Key<KnownItemsSlot> = Key::new("KNOWN_ITEMS_KEY");

static DUMMY_KNOWN_ITEMS: LazyLock<KnownItems> =
    LazyLock::new(|| KnownItems::new(Arc::new(DummyKnownItemsLookup)));

pub trait KnownItemsCargoProjectExt {
    /// The known items of the project, cached until the next Rust structure change or change
    /// that moves their nodes.
    fn known_items(&self, db: &RoverDb) -> KnownItems;
}

impl KnownItemsCargoProjectExt for CargoProject {
    fn known_items(&self, db: &RoverDb) -> KnownItems {
        let revision = db.revisions().rust_structure_stamp();
        let slot = self
            .user_data()
            .get_or_insert_with(&KNOWN_ITEMS_KEY, || Mutex::new(None));
        if let Some((cached_revision, items)) = &*slot.lock()
            && *cached_revision == revision
        {
            return Clone::clone(items);
        }
        let items = match self.workspace() {
            Some(workspace) => {
                KnownItems::new(Arc::new(RealKnownItemsLookup::new(workspace.clone())))
            }
            None => KnownItems::dummy(),
        };
        *slot.lock() = Some((revision, Clone::clone(&items)));
        items
    }
}

pub trait KnownItemsRsElementExt {
    /// The known items of the Cargo project of the element.
    fn known_items(&self, db: &RoverDb) -> KnownItems;
}

impl<T: RsElement + ?Sized> KnownItemsRsElementExt for T {
    fn known_items(&self, db: &RoverDb) -> KnownItems {
        match self.cargo_project(db) {
            Some(project) => KnownItemsCargoProjectExt::known_items(&*project, db),
            None => KnownItems::dummy(),
        }
    }
}

/// [`CargoProject`]-related object that allows to lookup Rust items in project dependencies,
/// including the standard library.
///
/// The accessors are named after the items, so [`KnownItems::clone`] returns the `Clone`
/// trait; use `Clone::clone(&items)` to copy the handle itself.
#[derive(Clone)]
pub struct KnownItems {
    lookup: Arc<dyn KnownItemsLookup>,
}

impl KnownItems {
    pub fn new(lookup: Arc<dyn KnownItemsLookup>) -> KnownItems {
        KnownItems { lookup }
    }

    /// Known items that never resolve, for elements outside of any Cargo project.
    pub fn dummy() -> KnownItems {
        Clone::clone(&*DUMMY_KNOWN_ITEMS)
    }

    pub fn find_lang_item_raw(
        &self,
        db: &RoverDb,
        lang_attribute: &str,
        crate_name: &str,
    ) -> Option<AnyRsNamedElement> {
        self.lookup.find_lang_item(db, lang_attribute, crate_name)
    }

    pub fn find_item_raw(
        &self,
        db: &RoverDb,
        path: &str,
        is_std: bool,
    ) -> Option<AnyRsNamedElement> {
        self.lookup.find_item(db, path, is_std)
    }

    /// Finds some known item by its "lang" attribute:
    ///
    /// ```rust,ignore
    /// #[lang = "deref"]
    /// trait Deref { ... }
    /// ```
    pub fn find_lang_item<T: FromPsiNode>(
        &self,
        db: &RoverDb,
        lang_attribute: &str,
        crate_name: &str,
    ) -> Option<T> {
        T::from_psi_node(
            self.find_lang_item_raw(db, lang_attribute, crate_name)?
                .psi(),
        )
    }

    pub fn find_item<T: FromPsiNode>(&self, db: &RoverDb, path: &str, is_std: bool) -> Option<T> {
        T::from_psi_node(self.find_item_raw(db, path, is_std)?.psi())
    }

    fn std_item<T: FromPsiNode>(&self, db: &RoverDb, path: &str) -> Option<T> {
        self.find_item(db, path, true)
    }

    fn core_lang_item<T: FromPsiNode>(&self, db: &RoverDb, lang_attribute: &str) -> Option<T> {
        self.find_lang_item(db, lang_attribute, AutoInjectedCrates::CORE)
    }

    pub fn vec(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "alloc::vec::Vec")
    }

    pub fn string(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "alloc::string::String")
    }

    pub fn arguments(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "core::fmt::Arguments")
    }

    pub fn option(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "core::option::Option")
    }

    pub fn result(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "core::result::Result")
    }

    pub fn rc(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "alloc::rc::Rc")
    }

    pub fn arc(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "alloc::sync::Arc")
            .or_else(|| self.std_item(db, "alloc::arc::Arc"))
    }

    pub fn cell(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "core::cell::Cell")
    }

    pub fn ref_cell(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "core::cell::RefCell")
    }

    pub fn unsafe_cell(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "core::cell::UnsafeCell")
    }

    pub fn mutex(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "std::sync::mutex::Mutex")
            .or_else(|| self.std_item(db, "std::sync::poison::mutex::Mutex"))
    }

    pub fn path(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "std::path::Path")
    }

    pub fn path_buf(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "std::path::PathBuf")
    }

    pub fn c_str(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.std_item(db, "std::ffi::CStr")
    }

    pub fn iterator(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::iter::Iterator")
    }

    #[allow(clippy::wrong_self_convention)]
    pub fn into_iterator(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::iter::IntoIterator")
    }

    pub fn as_ref(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::convert::AsRef")
    }

    pub fn as_mut(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::convert::AsMut")
    }

    pub fn from(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::convert::From")
    }

    pub fn try_from(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::convert::TryFrom")
    }

    #[allow(clippy::wrong_self_convention)]
    pub fn from_str(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::str::FromStr")
    }

    pub fn borrow(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::borrow::Borrow")
    }

    pub fn borrow_mut(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::borrow::BorrowMut")
    }

    pub fn hash(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::hash::Hash")
    }

    pub fn default(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::default::Default")
    }

    pub fn display(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::Display")
    }

    pub fn formatter(&self, db: &RoverDb) -> Option<PsiNode<RsStructItem>> {
        self.std_item(db, "core::fmt::Formatter")
    }

    pub fn to_owned(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "alloc::borrow::ToOwned")
    }

    pub fn to_string(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "alloc::string::ToString")
    }

    pub fn try_(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::ops::try_trait::Try")
            .or_else(|| self.std_item(db, "core::ops::try::Try"))
    }

    pub fn generator(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::ops::generator::Generator")
    }

    pub fn future(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::future::future::Future")
    }

    #[allow(clippy::wrong_self_convention)]
    pub fn into_future(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::future::into_future::IntoFuture")
    }

    pub fn octal(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::Octal")
    }

    pub fn lower_hex(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::LowerHex")
    }

    pub fn upper_hex(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::UpperHex")
    }

    pub fn pointer(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::Pointer")
    }

    pub fn binary(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::Binary")
    }

    pub fn lower_exp(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::LowerExp")
    }

    pub fn upper_exp(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::fmt::UpperExp")
    }

    pub fn deref(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "deref")
    }

    pub fn drop(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "drop")
    }

    pub fn sized(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "sized")
    }

    pub fn unsize(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "unsize")
    }

    pub fn coerce_unsized(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "coerce_unsized")
    }

    pub fn destruct(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "destruct")
    }

    pub fn meta_sized(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "meta_sized")
    }

    pub fn pointee_sized(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "pointee_sized")
    }

    pub fn fn_(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "fn")
    }

    pub fn fn_mut(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "fn_mut")
    }

    pub fn fn_once(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "fn_once")
    }

    pub fn async_fn(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "async_fn")
    }

    pub fn async_fn_mut(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "async_fn_mut")
    }

    pub fn async_fn_once(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "async_fn_once")
    }

    /// `Fn`, `FnMut` and `FnOnce`.
    pub fn fn_traits(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsTraitItem>> {
        [self.fn_(db), self.fn_mut(db), self.fn_once(db)]
            .into_iter()
            .flatten()
    }

    /// `AsyncFn`, `AsyncFnMut` and `AsyncFnOnce`.
    pub fn async_fn_traits(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsTraitItem>> {
        [
            self.async_fn(db),
            self.async_fn_mut(db),
            self.async_fn_once(db),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether `trait_` is one of the `Fn` and `AsyncFn` families of traits, the traits that
    /// accept the parenthesized `Trait(Args) -> Output` notation.
    pub fn is_fn_like_trait(&self, db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> bool {
        self.fn_traits(db)
            .chain(self.async_fn_traits(db))
            .any(|it| it == *trait_)
    }

    /// Whether `trait_` is `AsyncFn`, `AsyncFnMut` or `AsyncFnOnce`.
    pub fn is_async_fn_trait(&self, db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> bool {
        self.async_fn_traits(db).any(|it| it == *trait_)
    }

    pub fn index(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "index")
    }

    pub fn index_mut(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "index_mut")
    }

    pub fn clone(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "clone")
    }

    pub fn copy(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "copy")
    }

    pub fn partial_eq(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "eq")
    }

    /// `Eq` doesn't have its own lang attribute, so it is found by path.
    pub fn eq(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::cmp::Eq")
    }

    /// In some old versions of stdlib `PartialOrd` has the lang attribute "ord", but in the new
    /// stdlib it is "partial_ord" ("ord" is used for `Ord`). So "partial_ord" is tried first,
    /// and on failure the trait is resolved by path.
    pub fn partial_ord(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "partial_ord")
            .or_else(|| self.std_item(db, "core::cmp::PartialOrd"))
    }

    /// Some old versions of stdlib contain `Ord` without lang attribute.
    pub fn ord(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.std_item(db, "core::cmp::Ord")
    }

    /// Some stdlib versions don't have the `#[lang = "debug_trait"]` attribute on `Debug`, in
    /// which case the trait is found by path.
    pub fn debug(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        self.core_lang_item(db, "debug_trait")
            .or_else(|| self.std_item(db, "core::fmt::Debug"))
    }

    pub fn box_(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.find_lang_item(db, "owned_box", "alloc")
    }

    pub fn pin(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.find_lang_item(db, "pin", AutoInjectedCrates::CORE)
    }

    pub fn manually_drop(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.core_lang_item(db, "manually_drop")
    }

    /// `core::mem::drop`.
    pub fn drop_fn(&self, db: &RoverDb) -> Option<PsiNode<RsFunction>> {
        self.std_item(db, "core::mem::drop")
    }

    pub fn range(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.core_lang_item(db, "Range")
    }

    pub fn range_inclusive(&self, db: &RoverDb) -> Option<AnyRsStructOrEnumItemElement> {
        self.core_lang_item(db, "RangeInclusive")
    }

    pub fn range_inclusive_new(&self, db: &RoverDb) -> Option<PsiNode<RsFunction>> {
        self.core_lang_item(db, "range_inclusive_new")
    }
}

impl fmt::Debug for KnownItems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KnownItems")
    }
}

pub trait KnownItemsLookup: Send + Sync {
    fn find_lang_item(
        &self,
        db: &RoverDb,
        lang_attribute: &str,
        crate_name: &str,
    ) -> Option<AnyRsNamedElement>;

    fn find_item(&self, db: &RoverDb, path: &str, is_std: bool) -> Option<AnyRsNamedElement>;
}

struct DummyKnownItemsLookup;

impl KnownItemsLookup for DummyKnownItemsLookup {
    fn find_lang_item(
        &self,
        _db: &RoverDb,
        _lang_attribute: &str,
        _crate_name: &str,
    ) -> Option<AnyRsNamedElement> {
        None
    }

    fn find_item(&self, _db: &RoverDb, _path: &str, _is_std: bool) -> Option<AnyRsNamedElement> {
        None
    }
}

struct RealKnownItemsLookup {
    workspace: CargoWorkspace,
    lang_items: DashMap<SmolStr, Option<AnyRsNamedElement>>,
    resolved_items: DashMap<SmolStr, Option<AnyRsNamedElement>>,
}

impl RealKnownItemsLookup {
    fn new(workspace: CargoWorkspace) -> RealKnownItemsLookup {
        RealKnownItemsLookup {
            workspace,
            lang_items: DashMap::new(),
            resolved_items: DashMap::new(),
        }
    }
}

impl KnownItemsLookup for RealKnownItemsLookup {
    fn find_lang_item(
        &self,
        db: &RoverDb,
        lang_attribute: &str,
        crate_name: &str,
    ) -> Option<AnyRsNamedElement> {
        if let Some(item) = self.lang_items.get(lang_attribute) {
            return item.clone();
        }
        let item = RsLangItemIndex::find_lang_item(db, lang_attribute, crate_name);
        self.lang_items.insert(lang_attribute.into(), item.clone());
        item
    }

    fn find_item(&self, db: &RoverDb, path: &str, is_std: bool) -> Option<AnyRsNamedElement> {
        if let Some(item) = self.resolved_items.get(path) {
            return item.clone();
        }
        let item =
            resolve_string_path(db, path, &self.workspace, Some(is_std)).map(|(item, _)| item);
        self.resolved_items.insert(path.into(), item.clone());
        item
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownDerivableTrait {
    Clone,
    Copy,
    Debug,
    Default,
    Hash,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    // TODO: `Fail` also derives `Display`. Ignore it for now.
    Fail,
}

impl KnownDerivableTrait {
    pub const VALUES: [KnownDerivableTrait; 12] = [
        KnownDerivableTrait::Clone,
        KnownDerivableTrait::Copy,
        KnownDerivableTrait::Debug,
        KnownDerivableTrait::Default,
        KnownDerivableTrait::Hash,
        KnownDerivableTrait::PartialEq,
        KnownDerivableTrait::Eq,
        KnownDerivableTrait::PartialOrd,
        KnownDerivableTrait::Ord,
        KnownDerivableTrait::Serialize,
        KnownDerivableTrait::Deserialize,
        KnownDerivableTrait::Fail,
    ];

    pub fn name(self) -> &'static str {
        match self {
            KnownDerivableTrait::Clone => "Clone",
            KnownDerivableTrait::Copy => "Copy",
            KnownDerivableTrait::Debug => "Debug",
            KnownDerivableTrait::Default => "Default",
            KnownDerivableTrait::Hash => "Hash",
            KnownDerivableTrait::PartialEq => "PartialEq",
            KnownDerivableTrait::Eq => "Eq",
            KnownDerivableTrait::PartialOrd => "PartialOrd",
            KnownDerivableTrait::Ord => "Ord",
            KnownDerivableTrait::Serialize => "Serialize",
            KnownDerivableTrait::Deserialize => "Deserialize",
            KnownDerivableTrait::Fail => "Fail",
        }
    }

    pub fn dependencies(self) -> &'static [KnownDerivableTrait] {
        match self {
            KnownDerivableTrait::Copy => &[KnownDerivableTrait::Clone],
            KnownDerivableTrait::Eq | KnownDerivableTrait::PartialOrd => {
                &[KnownDerivableTrait::PartialEq]
            }
            KnownDerivableTrait::Ord => &[
                KnownDerivableTrait::PartialOrd,
                KnownDerivableTrait::Eq,
                KnownDerivableTrait::PartialEq,
            ],
            KnownDerivableTrait::Fail => &[KnownDerivableTrait::Debug],
            _ => &[],
        }
    }

    pub fn is_std(self) -> bool {
        !matches!(
            self,
            KnownDerivableTrait::Serialize
                | KnownDerivableTrait::Deserialize
                | KnownDerivableTrait::Fail
        )
    }

    pub fn find_trait(self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>> {
        match self {
            KnownDerivableTrait::Clone => items.clone(db),
            KnownDerivableTrait::Copy => items.copy(db),
            KnownDerivableTrait::Debug => items.debug(db),
            KnownDerivableTrait::Default => items.default(db),
            KnownDerivableTrait::Hash => items.hash(db),
            KnownDerivableTrait::PartialEq => items.partial_eq(db),
            KnownDerivableTrait::Eq => items.eq(db),
            KnownDerivableTrait::PartialOrd => items.partial_ord(db),
            KnownDerivableTrait::Ord => items.ord(db),
            KnownDerivableTrait::Serialize => items.find_item(db, "serde::Serialize", false),
            KnownDerivableTrait::Deserialize => items.find_item(db, "serde::Deserialize", false),
            KnownDerivableTrait::Fail => items.find_item(db, "failure::Fail", false),
        }
    }

    /// Whether to use a hardcoded trait impl rather than the proc macro expansion of the
    /// derive. Hardcoded impls of non-std derives aren't used if proc macro expansion is
    /// enabled.
    pub fn should_use_hardcoded_trait_derive(self) -> bool {
        self.is_std() || !ProcMacroApplicationService::is_derive_enabled()
    }

    /// The trait itself followed by the traits it requires to be derived too.
    pub fn with_dependencies(self) -> Vec<KnownDerivableTrait> {
        let mut result = vec![self];
        result.extend_from_slice(self.dependencies());
        result
    }
}

pub static KNOWN_DERIVABLE_TRAITS: LazyLock<FxHashMap<&'static str, KnownDerivableTrait>> =
    LazyLock::new(|| {
        KnownDerivableTrait::VALUES
            .into_iter()
            .map(|it| (it.name(), it))
            .collect()
    });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownMacro {
    Format,
    Vec,
    AddrOf,
    AddrOfMut,
    Env,
}

static KNOWN_MACRO_NAME_TO_VALUE: LazyLock<FxHashMap<&'static str, KnownMacro>> =
    LazyLock::new(|| {
        KnownMacro::VALUES
            .into_iter()
            .map(|it| (it.macro_name(), it))
            .collect()
    });

impl KnownMacro {
    pub const VALUES: [KnownMacro; 5] = [
        KnownMacro::Format,
        KnownMacro::Vec,
        KnownMacro::AddrOf,
        KnownMacro::AddrOfMut,
        KnownMacro::Env,
    ];

    pub fn macro_name(self) -> &'static str {
        match self {
            KnownMacro::Format => "format",
            KnownMacro::Vec => "vec",
            KnownMacro::AddrOf => "addr_of",
            KnownMacro::AddrOfMut => "addr_of_mut",
            KnownMacro::Env => "env",
        }
    }

    pub fn ret_ty(self, db: &RoverDb, items: &KnownItems) -> Ty {
        match self {
            KnownMacro::Format => items.string(db).as_ty(db),
            KnownMacro::Vec => items.vec(db).as_ty_with_subst(db, &[Ty::unknown()]),
            KnownMacro::AddrOf => Ty::new(TyKind::Pointer(TyPointer::new(
                Ty::unknown(),
                Mutability::Immutable,
            ))),
            KnownMacro::AddrOfMut => Ty::new(TyKind::Pointer(TyPointer::new(
                Ty::unknown(),
                Mutability::Mutable,
            ))),
            KnownMacro::Env => Ty::new(TyKind::Reference(TyReference::new(
                Ty::str(),
                Mutability::Immutable,
            ))),
        }
    }

    /// The known macro `macro_` defines, if it is a standard library macro (or is marked with
    /// `#[intellij_rust_std_macro]` in unit tests).
    pub fn of(db: &RoverDb, macro_: &AnyRsMacroDefinitionBase) -> Option<KnownMacro> {
        let is_std_macro = macro_.containing_crate(db).origin() == PackageOrigin::Stdlib
            || is_unit_test_mode()
                && macro_
                    .query_attributes(db)
                    .has_attribute(db, "intellij_rust_std_macro");
        if !is_std_macro {
            return None;
        }
        let name = macro_.name(db)?;
        KNOWN_MACRO_NAME_TO_VALUE.get(name.as_str()).copied()
    }
}
