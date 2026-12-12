//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AttachFileToModuleFix.kt

use std::cell::RefCell;

use rover_base::bundle::RsBundle;
use rover_base::constants::MOD_RS_FILE;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::Edition;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsElementExt, RsItemsOwnerExt};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsModDeclItem;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::editor_ext::EditorExt;
use crate::framework::refactoring::{ChooserCandidate, ExtractConstantUi};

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
        let available_modules = AttachFileToModuleFix::find_available_modules_for_file(db, file);
        let module_label = match available_modules.as_slice() {
            [] => return None,
            [module] => module.name(db),
            _ => None,
        };
        Some(AttachFileToModuleFix::new(file.clone(), module_label))
    }

    /// The modules `file` can be attached to: for `mod.rs`, the `mod.rs` and the crate roots of
    /// the parent directory; otherwise the `mod.rs` and the crate roots of its directory and,
    /// since edition 2018, the module file named after its directory.
    fn find_available_modules_for_file(db: &RoverDb, file: &RsFile) -> Vec<RsFile> {
        let Some(path) = file.path(db) else {
            return Vec::new();
        };
        let Some(pkg) = db
            .cargo_projects()
            .and_then(|projects| projects.find_package_for_file(&path))
        else {
            return Vec::new();
        };
        let Some(directory) = path.parent() else {
            return Vec::new();
        };
        let parent_directory = directory.parent();

        let mut modules = Vec::new();
        let crate_roots_in = |modules: &mut Vec<RsFile>, directory: Option<&VfsPath>| {
            for target in pkg.targets() {
                let crate_root = target.crate_root();
                if crate_root.parent().as_ref() == directory {
                    modules.extend(rs_file_at(db, &crate_root));
                }
            }
        };

        if is_module_file(db, file) {
            let mod_rs = parent_directory.as_ref().map(|it| it.join(MOD_RS_FILE));
            modules.extend(find_module(db, file, mod_rs.as_ref()));
            crate_roots_in(&mut modules, parent_directory.as_ref());
        } else {
            let mod_rs = directory.join(MOD_RS_FILE);
            modules.extend(find_module(db, file, Some(&mod_rs)));

            if pkg.edition() >= Edition::Edition2018 {
                let module_file = parent_directory
                    .as_ref()
                    .map(|it| it.join(&format!("{}.rs", directory.name())));
                modules.extend(find_module(db, file, module_file.as_ref()));
            }
            crate_roots_in(&mut modules, Some(&directory));
        }
        modules
    }

    /// Declares `file` in `target_file`; a `mod.rs` is declared by the name of its directory.
    fn insert_file_to_module(
        &self,
        ctx: &mut ActionContext<'_>,
        file: &RsFile,
        target_file: &RsFile,
    ) {
        let db = ctx.db;
        let Some(path) = file.path(db) else {
            return;
        };
        let name = if is_module_file(db, file) {
            path.parent().map(|it| it.name().to_owned())
        } else {
            Some(path.name_without_extension().to_owned())
        };
        let Some(name) = name else {
            return;
        };

        let factory = RsPsiFactory::new();
        let Some(mod_item) = factory.try_create_mod_decl_item(&name) else {
            let message = RsBundle::message("notification.content.could.not.create.mod", &[&name]);
            tracing::warn!("{message}");
            if let Some(editor) = ctx.editor() {
                editor.show_error_hint(message);
            }
            return;
        };

        let Some(inserted) = insert_mod_item(ctx, mod_item, target_file) else {
            return;
        };
        let Some(target_id) = inserted.file_id() else {
            return;
        };
        let offset = inserted.syntax(db).text_range().start();
        if let Some(editor) = ctx.editor()
            && editor.file_id() == target_id
        {
            editor.move_caret_to_offset(offset);
        }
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
        let available_modules =
            AttachFileToModuleFix::find_available_modules_for_file(ctx.db, &self.file);
        match available_modules.as_slice() {
            [] => {}
            [module] => self.insert_file_to_module(ctx, &self.file, module),
            _ => {
                if let Some(module) = select_module(ctx, &self.file, &available_modules) {
                    self.insert_file_to_module(ctx, &self.file, &module);
                }
            }
        }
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
    let mocked = MOCK.with(|mock| {
        mock.borrow()
            .as_ref()
            .map(|mock| mock(file, available_modules))
    });
    if let Some(selected) = mocked {
        return selected;
    }
    if is_unit_test_mode() {
        tracing::error!("You should set mock module selector via with_mock_module_attach_selector");
        return None;
    }

    let db = ctx.db;
    let candidates = available_modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let path = module.path(db);
            let root = module
                .containing_cargo_package(db)
                .map(|pkg| pkg.content_root());
            let label = match (&path, &root) {
                (Some(path), Some(root)) => {
                    path.relative_to(root).unwrap_or_else(|| path.to_string())
                }
                (Some(path), None) => path.to_string(),
                (None, _) => String::new(),
            };
            ChooserCandidate::new(index as u32, label)
        })
        .collect();
    let title = RsBundle::message("dialog.title.select.module", &[]);
    let index = ctx
        .ui
        .as_deref_mut()?
        .choose_insertion_point(title, candidates)?;
    available_modules.get(index).cloned()
}

/// The Rust file at `file` if it is a module of a crate other than `root`.
fn find_module(db: &RoverDb, root: &RsFile, file: Option<&VfsPath>) -> Option<RsFile> {
    let module = rs_file_at(db, file?)?;
    if module == *root || module.crate_root(db).is_none() {
        return None;
    }
    Some(module)
}

fn rs_file_at(db: &RoverDb, path: &VfsPath) -> Option<RsFile> {
    let file_id = db.vfs().find_file(path)?.file_id();
    RsFile::from_file_id(db, file_id)
}

/// Inserts `item` after the last `mod` declaration of `module`, or before its first item.
fn insert_mod_item(
    ctx: &mut ActionContext<'_>,
    item: RsModDeclItem,
    module: &RsFile,
) -> Option<PsiNode<RsModDeclItem>> {
    let db = ctx.db;
    let file_id = module.file_id()?;
    let root = module.syntax_node(db).syntax().clone();
    let mod_decls_count = root.children().filter_map(RsModDeclItem::cast).count();
    let existing_mod = root.children().filter_map(RsModDeclItem::cast).last();

    let factory = RsPsiFactory::new();
    let mut editor = SyntaxEditor::new(root.clone());
    let item = item.syntax().clone();
    if let Some(existing_mod) = existing_mod {
        editor.insert_all_after(
            existing_mod.syntax().clone(),
            vec![factory.create_newline().into(), item.into()],
        );
    } else if let Some(anchor) = module.psi_node().first_item(db) {
        editor.insert_all_before(
            anchor.syntax(db),
            vec![item.into(), factory.create_whitespace("\n\n").into()],
        );
    } else {
        let text = db.file_text(file_id);
        let text = text.as_deref().unwrap_or_default();
        let ends_with_inner_attr = root
            .children_with_tokens()
            .filter(|element| {
                !SyntaxKind::from_raw(element.kind()).is_some_and(SyntaxKind::is_trivia)
            })
            .last()
            .is_some_and(|element| element.kind() == SyntaxKind::INNER_ATTR.raw());
        let needed_line_breaks = if ends_with_inner_attr { 2 } else { 1 };
        let existing_line_breaks = text.len() - text.trim_end_matches('\n').len();
        if !text.is_empty() && existing_line_breaks < needed_line_breaks {
            let missing = "\n".repeat(needed_line_breaks - existing_line_breaks);
            editor.append_child(&root, factory.create_whitespace(&missing));
        }
        editor.append_child(&root, item);
    }

    let result = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot insert a mod declaration: {error}");
        return None;
    }

    let file = RsFile::from_file_id(db, file_id)?;
    let inserted = file
        .syntax_node(db)
        .syntax()
        .children()
        .filter_map(RsModDeclItem::cast)
        .nth(mod_decls_count)?;
    Some(PsiNode::new(inserted))
}

fn is_module_file(db: &RoverDb, file: &RsFile) -> bool {
    file.is_mod_rs_file(db)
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
