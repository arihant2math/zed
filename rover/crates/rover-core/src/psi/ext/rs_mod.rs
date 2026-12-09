//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMod.kt

use std::iter;

use rover_base::constants::MOD_RS_FILE;
use rover_base::vfs::VfsPath;
use rover_db::{CacheKey, CacheNs, RoverDb};
use rover_syntax::generated::nodes::RsModDeclItem;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::crate_::{CrateExt, CrateGraphServiceExt};
use crate::injected::RsDoctestLanguageInjectorRsElementExt;
pub use crate::psi::element::AnyRsMod;
use crate::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsFileNode};
use crate::psi::ext::{
    PsiElementExt, RsDocAndAttributeOwner, RsInnerAttributeOwner, RsItemsOwner, RsItemsOwnerExt,
    RsModDeclItemExt, RsNamedElement, RsQualifiedNamedElement, RsReferenceElement, RsVisibility,
    RsVisible,
};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::resolve2::find_file_inclusion_points_for;
use crate::stubs::index::rs_modules_index::RsModulesIndex;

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
        let file = RsFile::from_psi_node(self.psi());
        if file.as_ref().is_some_and(|file| file.is_mod_rs_file(db)) || self.is_crate_root(db) {
            return contextual_parent_directory(db, self);
        }

        let explicit_path = self.path_attribute(db);
        let super_mod = self.super_(db);
        let super_mod_dir = || {
            super_mod
                .as_ref()
                .and_then(|super_mod| super_mod.get_owned_directory(db, create_if_not_exists))
        };
        let (parent_directory, path) = match explicit_path {
            Some(explicit_path) => {
                if file.is_some() {
                    return contextual_parent_directory(db, self);
                }
                let parent_directory = match super_mod {
                    Some(AnyRsMod::File(_)) => contextual_parent_directory(db, self),
                    _ => super_mod_dir(),
                };
                (parent_directory, Some(explicit_path))
            }
            None => {
                let name = match &file {
                    Some(file) => file.name(db),
                    None => self.name(db).map(String::from),
                };
                (super_mod_dir(), name)
            }
        };
        let (parent_directory, path) = (parent_directory?, path?);

        // Don't strip the extension with the file name utilities to correctly process
        // relative paths like `./foo`
        let path = path.replace('\\', "/");
        let directory_path = path.strip_suffix(".rs").unwrap_or(&path);
        let directory = parent_directory.join(directory_path);
        let vfs = db.vfs();
        if vfs
            .find_file(&directory)
            .is_some_and(|it| it.is_directory())
        {
            Some(directory)
        } else if create_if_not_exists {
            vfs.create_directory(&directory).ok()?;
            Some(directory)
        } else {
            None
        }
    }

    fn is_crate_root(&self, db: &RoverDb) -> bool;
}

impl RsVisible for PsiNode<RsFileNode> {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        if self.is_crate_root(db) {
            return RsVisibility::Public;
        }
        declaration(db, self).map_or(RsVisibility::Private, |declaration| {
            declaration.visibility(db)
        })
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        if self.is_crate_root(db) {
            return true;
        }
        declaration(db, self).is_some_and(|declaration| declaration.is_public(db))
    }
}

impl RsMod for PsiNode<RsFileNode> {
    fn super_(&self, db: &RoverDb) -> Option<AnyRsMod> {
        let inclusion_points = find_file_inclusion_points_for(db, &RsFile::new(self.clone()));
        let inclusion_point = inclusion_points
            .iter()
            .min_by_key(|point| point.mod_data.crate_)?;
        let parent_mod_data = inclusion_point.mod_data.parent()?;
        parent_mod_data.to_rs_mod(db).into_iter().next()
    }

    // The file name is not enough here because the file name differs from the module name if
    // the mod declaration has the `path` attribute
    fn mod_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(name) = declaration(db, self).and_then(|declaration| declaration.name(db)) {
            return Some(name);
        }
        let file = RsFile::new(self.clone());
        let name = file.name(db)?;
        let path = file.path(db)?;
        if name != MOD_RS_FILE {
            Some(SmolStr::new(path.name_without_extension()))
        } else {
            path.parent().map(|parent| SmolStr::new(parent.name()))
        }
    }

    fn path_attribute(&self, db: &RoverDb) -> Option<String> {
        declaration(db, self)?.path_attribute(db)
    }

    fn owns_directory(&self, db: &RoverDb) -> bool {
        self.get_owned_directory(db, false).is_some()
    }

    fn is_crate_root(&self, db: &RoverDb) -> bool {
        let original = RsFile::new(self.clone()).original_file(db);
        if original.is_doctest_injection(db) {
            return true;
        }
        original.psi().file_id().is_some_and(|file_id| {
            db.crate_graph()
                .find_crate_by_root_mod(db, file_id)
                .is_some()
        })
    }
}

/// The directory of the file of the module, the file module is declared in for inline
/// modules.
fn contextual_parent_directory(
    db: &RoverDb,
    element: &(impl PsiElement + ?Sized),
) -> Option<VfsPath> {
    let file = element.contextual_file(db)?.original_file(db);
    db.file_path(file.psi().file_id()?)?.parent()
}

const MOD_DECL_KEY: CacheNs = CacheNs::new("MOD_DECL_KEY");

/// The declarations of the file module, the first one is considered the declaration of
/// the module.
fn declarations(db: &RoverDb, file: &PsiNode<RsFileNode>) -> Vec<PsiNode<RsModDeclItem>> {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return Vec::new();
    };
    let key = CacheKey::new(MOD_DECL_KEY, original.node_key());
    let deps = rust_structure_or_any_psi_modification_tracker(db, &original);
    db.cached(key, deps, || {
        if original.psi_node().is_crate_root(db) {
            Vec::new()
        } else {
            RsModulesIndex::get_declarations_for(db, &original)
        }
    })
}

fn declaration(db: &RoverDb, file: &PsiNode<RsFileNode>) -> Option<PsiNode<RsModDeclItem>> {
    declarations(db, file).into_iter().next()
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
        // For malformed programs, chain of `super`s may be infinite
        // because of cycles, and we need to detect this situation.
        let mut visited = FxHashSet::default();
        let first = AnyRsMod::from_psi_node(self.psi());
        iter::successors(first, |it| it.super_(db))
            .take_while(|it| visited.insert(it.clone()))
            .collect()
    }

    fn has_child_modules(&self, db: &RoverDb) -> bool {
        self.expanded_items_except_impls_and_uses(db)
            .iter()
            .any(|it| {
                matches!(
                    it,
                    AnyRsItemElement::ModItem(_) | AnyRsItemElement::ModDeclItem(_)
                )
            })
    }

    fn child_modules(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        self.expanded_items_except_impls_and_uses(db)
            .into_iter()
            .filter_map(|it| match it {
                AnyRsItemElement::ModDeclItem(decl) => decl
                    .reference(db)?
                    .resolve(db)
                    .and_then(|resolved| resolved.cast::<AnyRsMod>()),
                AnyRsItemElement::ModItem(mod_item) => Some(AnyRsMod::ModItem(mod_item)),
                _ => None,
            })
            .collect()
    }
}

pub trait RsModRsItemsOwnerExt: RsItemsOwner {
    /// The only cfg-enabled child module named `name`.
    fn get_child_module(&self, db: &RoverDb, name: &str) -> Option<AnyRsMod>;
}

impl<T: RsItemsOwner + ?Sized> RsModRsItemsOwnerExt for T {
    fn get_child_module(&self, db: &RoverDb, name: &str) -> Option<AnyRsMod> {
        let items = self
            .expanded_items_cached(db)
            .get_named_elements_if_cfg_enabled(db, name)?;
        let mut mods = items
            .iter()
            .filter_map(|item| AnyRsMod::from_psi_node(item.psi()));
        let single = mods.next()?;
        mods.next().is_none().then_some(single)
    }
}

/// The innermost module that is a parent of both modules.
pub fn common_parent_mod(db: &RoverDb, mod1: &AnyRsMod, mod2: &AnyRsMod) -> Option<AnyRsMod> {
    let super_mods1 = mod1.super_mods(db).into_iter().rev();
    let super_mods2 = mod2.super_mods(db).into_iter().rev();
    super_mods1
        .zip(super_mods2)
        .filter(|(super_mod1, super_mod2)| super_mod1 == super_mod2)
        .last()
        .map(|(super_mod, _)| super_mod)
}
