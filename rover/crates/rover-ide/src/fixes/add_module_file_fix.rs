//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddModuleFileFix.kt

use rover_base::bundle::RsBundle;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModDeclItem;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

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
            AddModuleFileFix::new(db, mod_decl.clone(), expand_module_first, Location::Directory),
        ]
    }

    /// The path of the module file relative to the owned directory of the containing module:
    /// `foo.rs` or `foo/mod.rs`.
    fn path(db: &RoverDb, mod_decl: &PsiNode<RsModDeclItem>, location: Location) -> String {
        todo!()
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
        todo!()
    }
}

/// The subdirectory `name` of `dir`, created if it does not exist.
fn get_or_create_subdirectory(ctx: &mut ActionContext<'_>, dir: &VfsPath, name: &str) -> VfsPath {
    todo!()
}
