//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleCodeFragmentContext.kt

use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBlock;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

#[derive(Debug, Default)]
pub struct RsConsoleCodeFragmentContext {
    items_names: Mutex<FxHashSet<SmolStr>>,
    has_added_names_from_prelude: AtomicBool,
    commands: Vec<String>,
}

impl RsConsoleCodeFragmentContext {
    /// Schedules collecting the names declared in the prelude of `code_fragment` once indexing is
    /// finished.
    pub fn new(db: &RoverDb, code_fragment: Option<&RsCodeFragment>) -> RsConsoleCodeFragmentContext {
        todo!()
    }

    fn add_items_names_from_prelude(&self, db: &RoverDb, code_fragment: &RsCodeFragment) {
        todo!()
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
        todo!()
    }

    pub fn update_context(&self, db: &RoverDb, code_fragment: &RsCodeFragment) {
        todo!()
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
        todo!()
    }

    fn find_any_crate_root(db: &RoverDb) -> Option<RsFile> {
        todo!()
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
        todo!()
    }
}
