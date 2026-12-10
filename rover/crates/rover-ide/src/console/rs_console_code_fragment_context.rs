//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleCodeFragmentContext.kt

use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::completion_utils::{OriginalFile, set_original_file};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{RsBlockExt, RsElementExt, RsFunctionExt};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::name_resolution::find_prelude;
use rover_core::resolve::namespace::TYPES_N_VALUES_N_MACROS;
use rover_core::resolve::processors::collect_names;
use rover_core::resolve2::{ItemProcessingMode, process_item_declarations};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsBlockExpr, RsFunction};
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

/// The name of the file of the console input, `RsConsoleView.VIRTUAL_FILE_NAME`.
pub const CONSOLE_VIRTUAL_FILE_NAME: &str = "IntellijRustRepl.rs";

/// The REPL code fragment `RustParserDefinition.createFile` makes of the console input `file`,
/// `None` if `file` is not the console input.
pub fn console_input_code_fragment(db: &RoverDb, file: &RsFile) -> Option<RsCodeFragment> {
    if file.name(db).as_deref() != Some(CONSOLE_VIRTUAL_FILE_NAME) {
        return None;
    }
    let context = RsConsoleCodeFragmentContext::create_context(db, None, &[String::new()]);
    let context = AnyRsElement::from_psi_node(context.psi())?;
    Some(RsCodeFragment::new_repl(&file.text(db), context))
}

#[derive(Debug, Default)]
pub struct RsConsoleCodeFragmentContext {
    items_names: Mutex<FxHashSet<SmolStr>>,
    has_added_names_from_prelude: AtomicBool,
    /// The fragment whose prelude has to be collected as soon as the indices are ready.
    pending_prelude: Mutex<Option<RsCodeFragment>>,
    commands: Vec<String>,
}

impl RsConsoleCodeFragmentContext {
    /// Schedules collecting the names declared in the prelude of `code_fragment` once indexing is
    /// finished.
    pub fn new(
        db: &RoverDb,
        code_fragment: Option<&RsCodeFragment>,
    ) -> RsConsoleCodeFragmentContext {
        let context = RsConsoleCodeFragmentContext::default();
        if let Some(code_fragment) = code_fragment {
            *context.pending_prelude.lock() = Some(code_fragment.clone());
            context.add_pending_prelude(db);
        }
        context
    }

    /// Collects the names of the prelude unless it is still being indexed, in which case the
    /// next [`Self::update_context`] retries.
    fn add_pending_prelude(&self, db: &RoverDb) {
        if db.is_dumb_mode() {
            return;
        }
        let Some(code_fragment) = self.pending_prelude.lock().take() else {
            return;
        };
        self.add_items_names_from_prelude(db, &code_fragment);
    }

    fn add_items_names_from_prelude(&self, db: &RoverDb, code_fragment: &RsCodeFragment) {
        let Some(prelude) = find_prelude(db, code_fragment) else {
            return;
        };

        let prelude_items_names = collect_names(|processor| {
            process_item_declarations(
                db,
                &prelude.into(),
                TYPES_N_VALUES_N_MACROS,
                processor,
                ItemProcessingMode::WithoutPrivateImports,
            )
        });
        self.items_names.lock().extend(prelude_items_names);
        self.has_added_names_from_prelude
            .store(true, Ordering::Release);
    }

    pub fn add_to_context(&mut self, last_command_context: &RsConsoleOneCommandContext) {
        let mut items_names = self.items_names.lock();
        if self.commands.is_empty()
            || last_command_context
                .items_names
                .iter()
                .any(|name| items_names.contains(name))
            || last_command_context.contains_use_directive
            || !self.has_added_names_from_prelude.load(Ordering::Acquire)
        {
            self.commands.push(last_command_context.command.clone());
        } else if let Some(last) = self.commands.last_mut() {
            last.push('\n');
            last.push_str(&last_command_context.command);
        }
        items_names.extend(last_command_context.items_names.iter().cloned());
    }

    pub fn update_context_async(&self, db: &RoverDb, code_fragment: &RsCodeFragment) {
        self.update_context(db, code_fragment);
    }

    pub fn update_context(&self, db: &RoverDb, code_fragment: &RsCodeFragment) {
        self.add_pending_prelude(db);
        let crate_root = code_fragment
            .crate_root(db)
            .and_then(|root| RsFile::from_psi_node(root.psi()));
        let block =
            RsConsoleCodeFragmentContext::create_context(db, crate_root.as_ref(), &self.commands);
        if let Some(context) = AnyRsElement::from_psi_node(block.psi()) {
            code_fragment.set_context(context);
        }
    }

    pub fn get_all_commands_text(&self) -> String {
        self.commands.join("\n")
    }

    pub fn clear_all_commands(&mut self) {
        self.commands.clear();
    }

    /// Builds the block that serves as the context of a code fragment: every command is put in a
    /// scope nested into the scope of the previous one, so that commands may redefine items.
    /// The context of the first command is `commands == [""]`.
    pub fn create_context(
        db: &RoverDb,
        original_crate_root: Option<&RsFile>,
        commands: &[String],
    ) -> PsiNode<RsBlock> {
        let functions_body = match commands {
            [] => String::new(),
            _ => format!(
                "{}{}",
                commands.join("\n{\n"),
                "\n}".repeat(commands.len() - 1)
            ),
        };
        let rs_file = RsPsiFactory::new().create_file(&format!("fn main() {{ {functions_body} }}"));

        let crate_root = original_crate_root
            .cloned()
            .or_else(|| RsConsoleCodeFragmentContext::find_any_crate_root(db));
        if let Some(crate_root) = crate_root {
            let text = crate_root.text(db);
            let edit = TextEdit::replace(TextRange::up_to(TextSize::of(&text)), rs_file.text(db));
            set_original_file(
                &rs_file.syntax(db),
                OriginalFile {
                    root: crate_root.psi(),
                    edit,
                },
            );
        }

        let function_block = rs_file
            .child_of_type::<PsiNode<RsFunction>>(db)
            .and_then(|function| function.block(db))
            .expect("invariant: the file consists of the `main` function");
        let mut block = function_block;
        for _ in 1..commands.len() {
            let nested = block
                .expanded_tail_expr(db)
                .and_then(|expr| expr.cast::<RsBlockExpr>())
                .and_then(|block_expr| block_expr.block(db));
            match nested {
                Some(nested) => block = nested,
                None => break,
            }
        }
        block
    }

    fn find_any_crate_root(db: &RoverDb) -> Option<RsFile> {
        let cargo_projects = db.cargo_projects()?;
        let cargo_project = cargo_projects.all_projects().into_iter().next()?;
        let crate_root = cargo_project
            .workspace()?
            .packages()
            .next()?
            .targets()
            .next()?
            .crate_root();
        let file_id = db.vfs().find_file(&crate_root)?.file_id();
        RsFile::from_file_id(db, file_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsConsoleOneCommandContext {
    pub command: String,
    pub items_names: FxHashSet<SmolStr>,
    pub contains_use_directive: bool,
}

impl RsConsoleOneCommandContext {
    pub fn new(db: &RoverDb, code_fragment: &RsCodeFragment) -> RsConsoleOneCommandContext {
        let items_names = code_fragment
            .named_elements_unique()
            .into_keys()
            .map(SmolStr::from)
            .collect();
        let elements = code_fragment.stmt_list();
        let command = elements
            .iter()
            .map(|element| element.text(db))
            .collect::<Vec<_>>()
            .join("\n");
        let contains_use_directive = elements
            .iter()
            .any(|element| element.kind() == SyntaxKind::USE_ITEM);
        RsConsoleOneCommandContext {
            command,
            items_names,
            contains_use_directive,
        }
    }
}
