//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/common/PsiOrStubInterfaces.kt

use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::ext::PathKind;

pub trait RsPathPsiOrStub: Sized {
    fn path(&self, db: &RoverDb) -> Option<Self>;
    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr>;
    fn has_colon_colon(&self, db: &RoverDb) -> bool;
    fn kind(&self, db: &RoverDb) -> PathKind;
}

pub trait RsMetaItemPsiOrStub: Sized {
    type Path: RsPathPsiOrStub;
    type Args: RsMetaItemArgsPsiOrStub<MetaItem = Self>;

    fn path(&self, db: &RoverDb) -> Option<Self::Path>;
    fn meta_item_args(&self, db: &RoverDb) -> Option<Self::Args>;

    fn meta_item_args_list(&self, db: &RoverDb) -> Vec<Self> {
        self.meta_item_args(db)
            .map(|args| args.meta_item_list(db))
            .unwrap_or_default()
    }

    fn has_eq(&self, db: &RoverDb) -> bool;
    fn value(&self, db: &RoverDb) -> Option<String>;

    /// Whether the meta item is wrapped in `unsafe(...)`, like `no_mangle` in
    /// `#[unsafe(no_mangle)]`.
    fn is_unsafe(&self, db: &RoverDb) -> bool;
}

pub trait RsMetaItemArgsPsiOrStub: Sized {
    type MetaItem: RsMetaItemPsiOrStub<Args = Self>;

    fn meta_item_list(&self, db: &RoverDb) -> Vec<Self::MetaItem>;
}

pub trait RsAttributeOwnerPsiOrStub<T: RsMetaItemPsiOrStub> {
    fn raw_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = T>;

    fn raw_outer_meta_items(&self, _db: &RoverDb) -> impl Iterator<Item = T> {
        std::iter::empty()
    }

    /// The crate of the PSI element, or of the PSI of the stub.
    fn containing_crate(&self, db: &RoverDb) -> CrateRef;
}

/// [`crate::psi::ext::RsAttrProcMacroOwner`] or
/// [`crate::stubs::RsAttrProcMacroOwnerStub`]
pub trait RsAttrProcMacroOwnerPsiOrStub<T: RsMetaItemPsiOrStub>:
    RsAttributeOwnerPsiOrStub<T>
{
}
