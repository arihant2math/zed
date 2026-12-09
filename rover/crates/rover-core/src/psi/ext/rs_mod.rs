//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMod.kt

use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

pub use crate::psi::element::AnyRsMod;
use crate::psi::element::{PsiNode, RsFileNode};
use crate::psi::ext::{
    RsDocAndAttributeOwner, RsInnerAttributeOwner, RsItemsOwner, RsNamedElement,
    RsQualifiedNamedElement, RsVisibility, RsVisible,
};

/// A module: a file or an inline module.
pub trait RsMod:
    RsQualifiedNamedElement + RsItemsOwner + RsVisible + RsDocAndAttributeOwner
{
    /// The parent module (`super::` in paths), in the same or another file.
    fn super_(&self, db: &RoverDb) -> Option<AnyRsMod>;

    /// The name of the module. Unlike the name of a file, the name of a file module is the
    /// name it is declared with.
    fn mod_name(&self, db: &RoverDb) -> Option<SmolStr>;

    /// The value of the `#[path]` attribute of the module. For non-inline modules it belongs
    /// to the module declaration.
    fn path_attribute(&self, db: &RoverDb) -> Option<String>;

    fn owns_directory(&self, db: &RoverDb) -> bool;

    /// The directory where the direct submodules of the module are located, created if it
    /// does not exist and `create_if_not_exists`.
    fn get_owned_directory(&self, db: &RoverDb, create_if_not_exists: bool) -> Option<VfsPath> {
        todo!()
    }

    fn is_crate_root(&self, db: &RoverDb) -> bool;
}

impl RsVisible for PsiNode<RsFileNode> {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        todo!()
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

impl RsMod for PsiNode<RsFileNode> {
    fn super_(&self, db: &RoverDb) -> Option<AnyRsMod> {
        todo!()
    }

    fn mod_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }

    fn path_attribute(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn owns_directory(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_crate_root(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

macro_rules! dispatch_mod {
    ($value:expr, |$it:ident| $body:expr) => {
        match $value {
            AnyRsMod::File($it) => $body,
            AnyRsMod::ModItem($it) => $body,
        }
    };
}

impl RsNamedElement for AnyRsMod {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_mod!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_mod!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsQualifiedNamedElement for AnyRsMod {
    fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
        dispatch_mod!(self, |it| it.crate_relative_path(db))
    }
}

impl RsVisible for AnyRsMod {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        dispatch_mod!(self, |it| it.visibility(db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        dispatch_mod!(self, |it| it.is_public(db))
    }
}

impl RsDocAndAttributeOwner for AnyRsMod {}

impl RsInnerAttributeOwner for AnyRsMod {}

impl RsMod for AnyRsMod {
    fn super_(&self, db: &RoverDb) -> Option<AnyRsMod> {
        dispatch_mod!(self, |it| it.super_(db))
    }

    fn mod_name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_mod!(self, |it| it.mod_name(db))
    }

    fn path_attribute(&self, db: &RoverDb) -> Option<String> {
        dispatch_mod!(self, |it| it.path_attribute(db))
    }

    fn owns_directory(&self, db: &RoverDb) -> bool {
        dispatch_mod!(self, |it| it.owns_directory(db))
    }

    fn get_owned_directory(&self, db: &RoverDb, create_if_not_exists: bool) -> Option<VfsPath> {
        dispatch_mod!(self, |it| it.get_owned_directory(db, create_if_not_exists))
    }

    fn is_crate_root(&self, db: &RoverDb) -> bool {
        dispatch_mod!(self, |it| it.is_crate_root(db))
    }
}

pub trait RsModExt: RsMod {
    /// The module and its parent modules up to the crate root, innermost first. Stops at a
    /// cycle of `super`s, which malformed programs can have.
    fn super_mods(&self, db: &RoverDb) -> Vec<AnyRsMod>;

    fn has_child_modules(&self, db: &RoverDb) -> bool;

    fn child_modules(&self, db: &RoverDb) -> Vec<AnyRsMod>;
}

impl<T: RsMod + ?Sized> RsModExt for T {
    fn super_mods(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        todo!()
    }

    fn has_child_modules(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn child_modules(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        todo!()
    }
}

pub trait RsModRsItemsOwnerExt: RsItemsOwner {
    /// The only cfg-enabled child module named `name`.
    fn get_child_module(&self, db: &RoverDb, name: &str) -> Option<AnyRsMod>;
}

impl<T: RsItemsOwner + ?Sized> RsModRsItemsOwnerExt for T {
    fn get_child_module(&self, db: &RoverDb, name: &str) -> Option<AnyRsMod> {
        todo!()
    }
}

/// The innermost module that is a parent of both modules.
pub fn common_parent_mod(db: &RoverDb, mod1: &AnyRsMod, mod2: &AnyRsMod) -> Option<AnyRsMod> {
    todo!()
}
