//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsVisibility.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem, RsForeignModItem, RsFunction,
    RsImplItem, RsMacro2, RsModDeclItem, RsModItem, RsNamedFieldDecl, RsStructItem, RsTraitAlias,
    RsTraitItem, RsTupleFieldDecl, RsTypeAlias, RsUseItem, RsVis,
};

use crate::psi::element::{AnyRsItemElement, AnyRsMod, PsiNode, RsElement};
pub use crate::stubs::stub_implementations::RsVisStubKind;

/// An element that has a visibility.
pub trait RsVisible: RsElement {
    fn visibility(&self, db: &RoverDb) -> RsVisibility;

    /// Whether the element is public; restricted visibility is considered public.
    fn is_public(&self, db: &RoverDb) -> bool;
}

/// An element whose visibility is given by its visibility modifier.
pub trait RsVisibilityOwner: RsVisible {
    fn vis(&self, db: &RoverDb) -> Option<PsiNode<RsVis>> {
        self.stub_children_of_type(db).into_iter().next()
    }
}

/// The visibility of an element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsVisibility {
    Private,
    Public,
    /// `pub(crate)`, `pub(super)`, `pub(in path)`: visible in the module and its descendants.
    Restricted(AnyRsMod),
}

impl RsVisibility {
    pub fn intersect(&self, db: &RoverDb, other: &RsVisibility) -> RsVisibility {
        todo!()
    }

    pub fn unite(&self, db: &RoverDb, other: &RsVisibility) -> RsVisibility {
        todo!()
    }

    /// The visibility modifier with a trailing space, like `pub(crate) `, empty for private.
    pub fn format(&self, db: &RoverDb) -> String {
        todo!()
    }
}

/// The visibility of a visibility owner given its visibility modifier.
fn owner_visibility(db: &RoverDb, vis: Option<PsiNode<RsVis>>) -> RsVisibility {
    vis.map_or(RsVisibility::Private, |vis| vis.visibility(db))
}

macro_rules! visibility_owners {
    ($($node:ty),+ $(,)?) => {
        $(
            impl RsVisible for PsiNode<$node> {
                fn visibility(&self, db: &RoverDb) -> RsVisibility {
                    owner_visibility(db, RsVisibilityOwner::vis(self, db))
                }

                fn is_public(&self, db: &RoverDb) -> bool {
                    RsVisibilityOwner::vis(self, db).is_some()
                }
            }

            impl RsVisibilityOwner for PsiNode<$node> {}
        )+
    };
}

visibility_owners!(
    RsConstant,
    RsEnumItem,
    RsExternCrateItem,
    RsForeignModItem,
    RsFunction,
    RsImplItem,
    RsMacro2,
    RsModDeclItem,
    RsModItem,
    RsStructItem,
    RsTraitAlias,
    RsTraitItem,
    RsTypeAlias,
    RsUseItem,
    RsEnumVariant,
    RsNamedFieldDecl,
    RsTupleFieldDecl,
);

impl RsVisible for AnyRsItemElement {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        owner_visibility(db, RsVisibilityOwner::vis(self, db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        RsVisibilityOwner::vis(self, db).is_some()
    }
}

impl RsVisibilityOwner for AnyRsItemElement {}

pub trait RsVisibilityRsVisibilityOwnerExt: RsVisibilityOwner {
    /// `icon` with the visibility of the element marked.
    fn icon_with_visibility(&self, db: &RoverDb, flags: u32, icon: RsIcon) -> RsIcon;
}

impl<T: RsVisibilityOwner + ?Sized> RsVisibilityRsVisibilityOwnerExt for T {
    fn icon_with_visibility(&self, db: &RoverDb, flags: u32, icon: RsIcon) -> RsIcon {
        todo!()
    }
}

pub trait RsVisibilityRsVisibleExt: RsVisible {
    /// Whether the element is visible from the module `mod_`.
    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool;
}

impl<T: RsVisible + ?Sized> RsVisibilityRsVisibleExt for T {
    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        todo!()
    }
}

pub trait RsVisibilityRsVisExt {
    fn stub_kind(&self, db: &RoverDb) -> RsVisStubKind;

    fn visibility(&self, db: &RoverDb) -> RsVisibility;
}

impl RsVisibilityRsVisExt for PsiNode<RsVis> {
    fn stub_kind(&self, db: &RoverDb) -> RsVisStubKind {
        todo!()
    }

    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        todo!()
    }
}
