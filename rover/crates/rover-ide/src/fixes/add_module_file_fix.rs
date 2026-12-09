//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddModuleFileFix.kt

use rover_base::bundle::RsBundle;
use rover_base::constants::MOD_RS_FILE;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::{RsMod, RsNamedElement, RsReferenceElement};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_db::edit::FileSystemEdit;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsModDeclItem;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::refactoring::rs_promote_module_to_directory_action::RsPromoteModuleToDirectoryAction;

/// Where the file of a module goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Location {
    /// In the same directory: `mod foo` creates `foo.rs`.
    File,
    /// In a subdirectory: `mod foo` creates `foo/mod.rs`.
    Directory,
}

/// Creates the file of the module a `mod` declaration declares, or opens it if it exists.
#[derive(Debug, Clone)]
pub struct AddModuleFileFix {
    mod_decl: PsiNode<RsModDeclItem>,
    expand_module_first: bool,
    location: Location,
    text: String,
}

impl AddModuleFileFix {
    /// If `expand_module_first`, the file containing `mod_decl` is first turned into a
    /// directory module.
    pub fn new(
        db: &RoverDb,
        mod_decl: PsiNode<RsModDeclItem>,
        expand_module_first: bool,
        location: Location,
    ) -> AddModuleFileFix {
        let path = AddModuleFileFix::path(db, &mod_decl, location);
        let text = RsBundle::message("intention.name.create.module.file", &[&path]);
        AddModuleFileFix {
            mod_decl,
            expand_module_first,
            location,
            text,
        }
    }

    /// The fixes creating the module file in both locations.
    pub fn create_fixes(
        db: &RoverDb,
        mod_decl: &PsiNode<RsModDeclItem>,
        expand_module_first: bool,
    ) -> Vec<AddModuleFileFix> {
        vec![
            AddModuleFileFix::new(db, mod_decl.clone(), expand_module_first, Location::File),
            AddModuleFileFix::new(
                db,
                mod_decl.clone(),
                expand_module_first,
                Location::Directory,
            ),
        ]
    }

    /// The path of the module file relative to the owned directory of the containing module:
    /// `foo.rs` or `foo/mod.rs`.
    fn path(db: &RoverDb, mod_decl: &PsiNode<RsModDeclItem>, location: Location) -> String {
        let name = mod_decl.name(db).unwrap_or_default();
        match location {
            Location::File => format!("{name}.rs"),
            Location::Directory => format!("{name}/mod.rs"),
        }
    }
}

impl RsQuickFixBase for AddModuleFileFix {
    type Element = PsiNode<RsModDeclItem>;

    fn element(&self) -> &PsiNode<RsModDeclItem> {
        &self.mod_decl
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.module.file", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsModDeclItem>) {
        let db = ctx.db;
        let element = if self.expand_module_first {
            match expand_containing_module(ctx, element) {
                Some(element) => element,
                None => return,
            }
        } else {
            element.clone()
        };

        let resolves_to_file = element
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|resolved| resolved.containing_file(db))
            .is_some();
        if resolves_to_file {
            return;
        }

        let Some(dir) = element
            .containing_mod(db)
            .and_then(|module| module.get_owned_directory(db, true))
        else {
            return;
        };
        let name = element.name(db).unwrap_or_default();
        let path = match self.location {
            Location::File => dir.join(&format!("{name}.rs")),
            Location::Directory => get_or_create_subdirectory(ctx, &dir, &name).join(MOD_RS_FILE),
        };
        if db.vfs().find_file(&path).is_some() {
            tracing::error!("cannot create the module file `{path}`: it already exists");
            return;
        }
        ctx.transaction
            .add_file_system_edit(FileSystemEdit::Create {
                path,
                text: String::new(),
            });
    }
}

/// Turns the file containing `mod_decl` into a directory module and returns the declaration
/// in the moved file.
fn expand_containing_module(
    ctx: &mut ActionContext<'_>,
    mod_decl: &PsiNode<RsModDeclItem>,
) -> Option<PsiNode<RsModDeclItem>> {
    let db = ctx.db;
    let file = mod_decl.containing_file(db)?.as_file()?.clone();
    let range = mod_decl.text_range();
    let new_path =
        RsPromoteModuleToDirectoryAction::expand_module(db, &mut ctx.transaction, &file)?;
    if let Err(error) = ctx.commit() {
        tracing::error!("cannot expand the module: {error}");
        return None;
    }

    let file_id = db.vfs().find_file(&new_path)?.file_id();
    let root = RsFile::from_file_id(db, file_id)?.syntax_node(db);
    root.syntax()
        .descendants()
        .filter_map(RsModDeclItem::cast)
        .find(|decl| decl.syntax().text_range() == range)
        .map(PsiNode::new)
}

/// The subdirectory `name` of `dir`, created if it does not exist.
fn get_or_create_subdirectory(ctx: &mut ActionContext<'_>, dir: &VfsPath, name: &str) -> VfsPath {
    let vfs = ctx.db.vfs();
    let subdirectory = dir.join(name);
    let exists = vfs
        .find_file(&subdirectory)
        .is_some_and(|file| file.is_directory());
    if !exists && let Err(error) = vfs.create_directory(&subdirectory) {
        tracing::error!("cannot create the directory `{subdirectory}`: {error}");
    }
    subdirectory
}
