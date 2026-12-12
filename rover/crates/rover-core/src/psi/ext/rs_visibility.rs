//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsVisibility.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem, RsForeignModItem, RsFunction,
    RsImplItem, RsMacro2, RsMembers, RsModDeclItem, RsModItem, RsNamedFieldDecl, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTupleFieldDecl, RsTypeAlias, RsUseItem, RsVis,
};

use rover_syntax::generated::SyntaxKind;

use crate::psi::element::{
    AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement,
};
use crate::psi::ext::{
    PsiElementExt, PsiElementPsiNodeExt, RsElementExt, RsEnumVariantExt, RsMod, RsModExt,
    RsQualifiedNamedElement, RsReferenceElement, RsTraitRefExt, common_parent_mod,
};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::resolve2::find_file_inclusion_points_for;
use crate::stubs::index::rs_modules_index::RsModulesIndex;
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
        match (self, other) {
            (RsVisibility::Private, _) => RsVisibility::Private,
            (RsVisibility::Public, _) => other.clone(),
            (RsVisibility::Restricted(_), RsVisibility::Private) => RsVisibility::Private,
            (RsVisibility::Restricted(_), RsVisibility::Public) => self.clone(),
            (RsVisibility::Restricted(in_mod), RsVisibility::Restricted(other_in_mod)) => {
                if in_mod.super_mods(db).contains(other_in_mod) {
                    self.clone()
                } else {
                    other.clone()
                }
            }
        }
    }

    pub fn unite(&self, db: &RoverDb, other: &RsVisibility) -> RsVisibility {
        match (self, other) {
            (RsVisibility::Restricted(in_mod), RsVisibility::Restricted(other_in_mod)) => {
                match common_parent_mod(db, in_mod, other_in_mod) {
                    Some(common_parent) => RsVisibility::Restricted(common_parent),
                    None => RsVisibility::Public,
                }
            }
            (RsVisibility::Private, RsVisibility::Private) => RsVisibility::Private,
            _ => RsVisibility::Public,
        }
    }

    /// The visibility modifier with a trailing space, like `pub(crate) `, empty for private.
    pub fn format(&self, db: &RoverDb) -> String {
        match self {
            RsVisibility::Private => String::new(),
            RsVisibility::Public => "pub ".to_owned(),
            RsVisibility::Restricted(in_mod) => {
                if in_mod.is_crate_root(db) {
                    "pub(crate) ".to_owned()
                } else {
                    let path = in_mod.crate_relative_path(db).unwrap_or_default();
                    format!("pub(in crate{path}) ")
                }
            }
        }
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
    RsNamedFieldDecl,
    RsTupleFieldDecl,
);

impl RsVisible for PsiNode<RsEnumVariant> {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        self.parent_enum(db).visibility(db)
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        self.parent_enum(db).is_public(db)
    }
}

impl RsVisibilityOwner for PsiNode<RsEnumVariant> {}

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
    fn icon_with_visibility(&self, _db: &RoverDb, _flags: u32, icon: RsIcon) -> RsIcon {
        icon
    }
}

pub trait RsVisibilityRsVisibleExt: RsVisible {
    /// Whether the element is visible from the module `mod_`.
    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool;
}

impl<T: RsVisible + ?Sized> RsVisibilityRsVisibleExt for T {
    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        // Modules with multiple declarations are visible from everywhere, which avoids
        // false-positive "module is private" errors at the cost of false negatives.
        let this_file = RsFile::from_psi_node(self.psi());
        if let Some(file) = &this_file
            && file_declaration_count(db, file) > 1
        {
            return true;
        }

        let visibility = self.visibility(db);
        let is_restricted = matches!(visibility, RsVisibility::Restricted(_));
        let element_mod = match visibility {
            RsVisibility::Public => return true,
            RsVisibility::Private => {
                let parent = match AnyRsMod::from_psi_node(self.psi()) {
                    Some(this_mod) => this_mod.super_(db),
                    None => self.containing_mod(db),
                };
                let Some(parent) = parent else {
                    return true;
                };
                parent
            }
            RsVisibility::Restricted(in_mod) => in_mod,
        };

        // Any item of any super module of `mod_` is accessible, `super_mods` includes `mod_`.
        if mod_.super_mods(db).contains(&element_mod) {
            return true;
        }
        // A file can be a module of several crates, like `tests/common.rs` that is both a test
        // target and a module of the other test targets: its `pub(crate)` items are visible in
        // all of them, while the visibility is computed relative to only one of their roots
        if is_restricted && element_mod.is_crate_root(db) && is_included_in_crate_of(db, self, mod_)
        {
            return true;
        }
        if let AnyRsMod::File(file) = mod_
            && let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db)
            && AnyRsMod::from(original) == element_mod
        {
            return true;
        }

        // Fields of enum variants of a pub enum are public.
        if self.kind() == SyntaxKind::NAMED_FIELD_DECL
            && self
                .parent(db)
                .and_then(|block_fields| block_fields.parent(db))
                .is_some_and(|variant| variant.kind() == SyntaxKind::ENUM_VARIANT)
        {
            return true;
        }

        let Some(members) = self
            .context(db)
            .and_then(|context| context.cast::<RsMembers>())
        else {
            return false;
        };
        let Some(parent) = members.context(db) else {
            return true;
        };
        match parent.kind() {
            // Associated items of a pub trait are public.
            SyntaxKind::IMPL_ITEM => {
                let Some(impl_item) = parent.cast::<RsImplItem>() else {
                    return false;
                };
                match impl_item.trait_ref(db) {
                    Some(trait_ref) => trait_ref
                        .resolve_to_trait(db)
                        .is_none_or(|trait_item| trait_item.is_visible_from(db, mod_)),
                    None => false,
                }
            }
            SyntaxKind::TRAIT_ITEM => parent
                .cast::<RsTraitItem>()
                .is_some_and(|trait_item| trait_item.is_visible_from(db, mod_)),
            _ => false,
        }
    }
}

pub trait RsVisibilityRsVisExt {
    fn stub_kind(&self, db: &RoverDb) -> RsVisStubKind;

    fn visibility(&self, db: &RoverDb) -> RsVisibility;
}

impl RsVisibilityRsVisExt for PsiNode<RsVis> {
    fn stub_kind(&self, db: &RoverDb) -> RsVisStubKind {
        if let Some(stub) = self.green_stub(db) {
            return stub.kind;
        }
        match self.try_syntax_node(db) {
            Some(vis) if vis.crate_().is_some() => RsVisStubKind::Crate,
            Some(vis) if vis.vis_restriction().is_some() => RsVisStubKind::Restricted,
            _ => RsVisStubKind::Pub,
        }
    }

    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        match self.stub_kind(db) {
            RsVisStubKind::Pub => RsVisibility::Public,
            RsVisStubKind::Crate => self
                .crate_root(db)
                .map_or(RsVisibility::Public, RsVisibility::Restricted),
            RsVisStubKind::Restricted => self
                .vis_restriction(db)
                .and_then(|restriction| restriction.path(db))
                .and_then(|path| path.reference(db))
                .and_then(|reference| reference.resolve(db))
                .and_then(|resolved| AnyRsMod::from_psi_node(resolved.psi()))
                .map_or(RsVisibility::Public, RsVisibility::Restricted),
        }
    }
}

/// Whether the file of `element` is a module of the crate of `mod_`.
fn is_included_in_crate_of<T: PsiElement + ?Sized>(
    db: &RoverDb,
    element: &T,
    mod_: &AnyRsMod,
) -> bool {
    let Some(file) = element.containing_rs_file_skipping_code_fragments(db) else {
        return false;
    };
    let Some(crate_id) = mod_.containing_crate(db).id() else {
        return false;
    };
    find_file_inclusion_points_for(db, &file)
        .iter()
        .any(|point| point.mod_data.crate_ == crate_id)
}

/// The number of `mod` declarations of the file, `RsFile.declarations.size`.
fn file_declaration_count(db: &RoverDb, file: &RsFile) -> usize {
    let RsFileBase::File(original) = file.original_file(db) else {
        return 0;
    };
    if original.psi_node().is_crate_root(db) {
        return 0;
    }
    RsModulesIndex::get_declarations_for(db, &original).len()
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_db::stubs::StubTree;
    use rover_syntax::ast_traits::AstNode;
    use rover_syntax::generated::nodes::{RsEnumVariant, RsModItem};

    use super::*;
    use crate::psi::element::test_utils::*;
    use crate::psi::ext::RsNamedElement;

    const TEXT: &str = "
mod inner {
    pub enum Mode { Auto, Never }
    enum Hidden { Secret, pub Marked }
    mod child {}
}
mod user {}
";

    fn stub_based<N: AstNode>(db: &RoverDb, file: FileId, name: &str) -> PsiNode<N>
    where
        PsiNode<N>: RsNamedElement,
    {
        let tree = db.file_stub(file).unwrap();
        let node = tree
            .descendants(StubTree::ROOT)
            .filter_map(|id| PsiNode::<N>::from_stub_tree(file, &tree, id))
            .find(|it| it.name(db).as_deref() == Some(name))
            .unwrap();
        assert!(node.is_stub_based());
        node
    }

    fn ast_based<N: AstNode>(db: &RoverDb, file: FileId, name: &str) -> PsiNode<N>
    where
        PsiNode<N>: RsNamedElement,
    {
        let node = db
            .rust_syntax(file)
            .unwrap()
            .descendants()
            .filter_map(N::cast)
            .map(PsiNode::new)
            .find(|it| it.name(db).as_deref() == Some(name))
            .unwrap();
        assert!(!node.is_stub_based());
        node
    }

    fn module(db: &RoverDb, file: FileId, name: &str) -> AnyRsMod {
        AnyRsMod::ModItem(stub_based::<RsModItem>(db, file, name))
    }

    #[test]
    fn variants_of_a_public_enum_are_visible_outside_its_module() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let user = module(&db, file, "user");
        let child = module(&db, file, "child");
        for variant in [
            stub_based::<RsEnumVariant>(&db, file, "Auto"),
            ast_based::<RsEnumVariant>(&db, file, "Never"),
        ] {
            assert_eq!(variant.visibility(&db), RsVisibility::Public);
            assert!(variant.is_public(&db));
            assert!(variant.is_visible_from(&db, &user));
            assert!(variant.is_visible_from(&db, &child));
        }
    }

    #[test]
    fn variants_take_the_visibility_of_their_enum() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        for variant in [
            stub_based::<RsEnumVariant>(&db, file, "Secret"),
            ast_based::<RsEnumVariant>(&db, file, "Secret"),
            stub_based::<RsEnumVariant>(&db, file, "Marked"),
            ast_based::<RsEnumVariant>(&db, file, "Marked"),
        ] {
            assert_eq!(variant.visibility(&db), RsVisibility::Private);
            assert!(!variant.is_public(&db));
        }
    }
}
