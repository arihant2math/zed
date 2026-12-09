//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AttachFileToModuleFix.kt

use std::cell::RefCell;

use rover_base::bundle::RsBundle;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModDeclItem;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Chooses the module to attach a file to among the candidates, replacing the UI in tests.
pub type ModuleAttachSelector = Box<dyn Fn(&RsFile, &[RsFile]) -> Option<RsFile>>;

thread_local! {
    static MOCK: RefCell<Option<ModuleAttachSelector>> = const { RefCell::new(None) };
}

/// Attaches a file that is not part of the module tree to a module by adding a `mod`
/// declaration for it:
///
/// ```text
/// foo.rs (not attached)
/// lib.rs
/// ```
///
/// becomes
///
/// ```text
/// foo.rs
/// lib.rs
///  mod foo;
/// ```
#[derive(Debug, Clone)]
pub struct AttachFileToModuleFix {
    file: RsFile,
    target_module_name: Option<String>,
}

impl AttachFileToModuleFix {
    pub fn new(file: RsFile, target_module_name: Option<String>) -> AttachFileToModuleFix {
        AttachFileToModuleFix {
            file,
            target_module_name,
        }
    }

    /// The fix for `file` if there are modules it can be attached to; it is named after the
    /// module if there is only one.
    pub fn create_if_compatible(db: &RoverDb, file: &RsFile) -> Option<AttachFileToModuleFix> {
        todo!()
    }

    /// The modules `file` can be attached to: for `mod.rs`, the `mod.rs` and the crate roots of
    /// the parent directory; otherwise the `mod.rs` and the crate roots of its directory and,
    /// since edition 2018, the module file named after its directory.
    fn find_available_modules_for_file(db: &RoverDb, file: &RsFile) -> Vec<RsFile> {
        todo!()
    }

    /// Declares `file` in `target_file`; a `mod.rs` is declared by the name of its directory.
    fn insert_file_to_module(&self, ctx: &mut ActionContext<'_>, file: &RsFile, target_file: &RsFile) {
        todo!()
    }
}

impl LocalQuickFix for AttachFileToModuleFix {
    fn name(&self) -> String {
        let target = self.target_module_name.as_deref().unwrap_or("a module");
        RsBundle::message("intention.name.attach.file.to", &[&target])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }
}

/// Asks the user which of `available_modules` to attach `file` to.
fn select_module(
    ctx: &mut ActionContext<'_>,
    file: &RsFile,
    available_modules: &[RsFile],
) -> Option<RsFile> {
    todo!()
}

/// The Rust file at `file` if it is a module of a crate other than `root`.
fn find_module(db: &RoverDb, root: &RsFile, file: Option<&VfsPath>) -> Option<RsFile> {
    todo!()
}

/// Inserts `item` after the last `mod` declaration of `module`, or before its first item.
fn insert_mod_item(
    ctx: &mut ActionContext<'_>,
    item: RsModDeclItem,
    module: &RsFile,
) -> Option<PsiNode<RsModDeclItem>> {
    todo!()
}

fn is_module_file(db: &RoverDb, file: &RsFile) -> bool {
    todo!()
}

/// Runs `f` with `mock` choosing the module to attach files to.
pub fn with_mock_module_attach_selector(mock: ModuleAttachSelector, f: impl FnOnce()) {
    struct Reset;

    impl Drop for Reset {
        fn drop(&mut self) {
            MOCK.with(|it| it.borrow_mut().take());
        }
    }

    MOCK.with(|it| *it.borrow_mut() = Some(mock));
    let _reset = Reset;
    f();
}
