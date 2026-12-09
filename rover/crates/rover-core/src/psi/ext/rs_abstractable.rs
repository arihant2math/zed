//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAbstractable.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsFunction, RsImplItem, RsTraitItem, RsTypeAlias,
};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsDocAndAttributeOwner, RsNameIdentifierOwner, RsNamedElement, RsTraitOrImpl, RsVisibility,
    RsVisible,
};

/// An associated item: a function, a constant or a type alias, which can be abstract in
/// traits.
pub trait RsAbstractable: RsNameIdentifierOwner + RsVisible + RsDocAndAttributeOwner {
    fn is_abstract(&self, db: &RoverDb) -> bool;

    /// The icon of the item. Without `allow_name_resolution`, the owner is determined
    /// syntactically.
    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon;
}

any_rs_enum! {
    $ dispatch_abstractable;
    /// An IntelliJ-Rust `RsAbstractable`.
    AnyRsAbstractable {
        Constant(RsConstant) = CONSTANT,
        Function(RsFunction) = FUNCTION,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
    }
}

impl RsNamedElement for AnyRsAbstractable {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_abstractable!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_abstractable!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsNameIdentifierOwner for AnyRsAbstractable {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_abstractable!(self, |it| it.name_identifier(db))
    }
}

impl RsVisible for AnyRsAbstractable {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        dispatch_abstractable!(self, |it| it.visibility(db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        dispatch_abstractable!(self, |it| it.is_public(db))
    }
}

impl RsDocAndAttributeOwner for AnyRsAbstractable {}

impl RsAbstractable for AnyRsAbstractable {
    fn is_abstract(&self, db: &RoverDb) -> bool {
        dispatch_abstractable!(self, |it| it.is_abstract(db))
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        dispatch_abstractable!(self, |it| it.icon(db, flags, allow_name_resolution))
    }
}

/// Where an associated item is declared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsAbstractableOwner {
    Free,
    Foreign,
    Trait(PsiNode<RsTraitItem>),
    Impl {
        impl_: PsiNode<RsImplItem>,
        is_inherent: bool,
    },
}

impl RsAbstractableOwner {
    pub fn is_inherent_impl(&self) -> bool {
        matches!(
            self,
            RsAbstractableOwner::Impl {
                is_inherent: true,
                ..
            }
        )
    }

    pub fn is_trait_impl(&self) -> bool {
        matches!(
            self,
            RsAbstractableOwner::Impl {
                is_inherent: false,
                ..
            }
        )
    }

    pub fn is_impl_or_trait(&self) -> bool {
        matches!(
            self,
            RsAbstractableOwner::Impl { .. } | RsAbstractableOwner::Trait(_)
        )
    }
}

pub trait RsAbstractableExt: RsAbstractable {
    /// Where the item is declared, following contexts.
    fn owner(&self, db: &RoverDb) -> RsAbstractableOwner;

    /// Where the item is declared, following syntactic (stub) parents only.
    fn owner_by_syntax_only(&self, db: &RoverDb) -> RsAbstractableOwner;

    /// The item of the implemented trait that an item of a trait impl implements.
    fn super_item(&self, db: &RoverDb) -> Option<AnyRsAbstractable>;

    /// The items of the impls of the trait that implement this trait item.
    fn search_for_implementations(&self, db: &RoverDb) -> Vec<AnyRsAbstractable>;

    /// Whether a trait item can be accessed by the trait name, like `Trait::foo`: only if it
    /// has a `self` parameter or `Self` in its signature.
    fn can_be_accessed_by_trait_name(&self, db: &RoverDb) -> bool;
}

impl<T: RsAbstractable + ?Sized> RsAbstractableExt for T {
    fn owner(&self, db: &RoverDb) -> RsAbstractableOwner {
        todo!()
    }

    fn owner_by_syntax_only(&self, db: &RoverDb) -> RsAbstractableOwner {
        todo!()
    }

    fn super_item(&self, db: &RoverDb) -> Option<AnyRsAbstractable> {
        todo!()
    }

    fn search_for_implementations(&self, db: &RoverDb) -> Vec<AnyRsAbstractable> {
        todo!()
    }

    fn can_be_accessed_by_trait_name(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

pub trait RsAbstractableRsTraitOrImplExt: RsTraitOrImpl {
    /// The member of this trait or impl with the same kind and name as `element`.
    fn find_corresponding_element(
        &self,
        db: &RoverDb,
        element: &AnyRsAbstractable,
    ) -> Option<AnyRsAbstractable>;
}

impl<T: RsTraitOrImpl + ?Sized> RsAbstractableRsTraitOrImplExt for T {
    fn find_corresponding_element(
        &self,
        db: &RoverDb,
        element: &AnyRsAbstractable,
    ) -> Option<AnyRsAbstractable> {
        todo!()
    }
}
