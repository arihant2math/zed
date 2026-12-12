//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleVariablesView.kt
//!
//! The code analysis of the Rust REPL console: the commands run so far, their declarations
//! and the completion of new commands in their context.

use lsp_types as lsp;
use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::{Change, RoverDb};
use rover_ide::console::{RsConsoleCodeFragmentContext, RsConsoleOneCommandContext};
use rover_ide::framework::{FilePosition, StructureViewElement};
use rover_ide::structure::RsPsiStructureViewFactory;
use rustc_hash::FxHashMap;

use crate::convert;
use crate::engine::completion;
use crate::protocol::ConsoleVariable;
use crate::sandbox::Sandbox;

/// The successfully executed commands of each console session, the context of its completion
/// and analysis.
#[derive(Debug, Default)]
pub struct Consoles {
    contexts: Mutex<FxHashMap<String, RsConsoleCodeFragmentContext>>,
}

/// A REPL fragment of `text` in the context of the commands of `context`.
fn repl_fragment(db: &RoverDb, text: &str) -> Option<RsCodeFragment> {
    let block = RsConsoleCodeFragmentContext::create_context(db, None, &[]);
    let context = AnyRsElement::from_psi_node(block.psi())?;
    Some(RsCodeFragment::new_repl(text, context))
}

impl Consoles {
    pub fn open(&self, db: &RoverDb, session_id: &str) {
        let fragment = repl_fragment(db, "");
        let context = RsConsoleCodeFragmentContext::new(db, fragment.as_ref());
        self.contexts.lock().insert(session_id.to_owned(), context);
    }

    /// Records an executed command: a successful command is added to the context, `:clear`
    /// clears it.
    pub fn executed(&self, db: &RoverDb, session_id: &str, command: Option<&str>, success: bool) {
        let Some(command) = command.map(str::trim).filter(|it| !it.is_empty()) else {
            return;
        };
        let mut contexts = self.contexts.lock();
        let Some(context) = contexts.get_mut(session_id) else {
            return;
        };
        if command.starts_with(':') {
            if command == ":clear" {
                context.clear_all_commands();
            }
            return;
        }
        if !success {
            return;
        }
        if let Some(fragment) = repl_fragment(db, command) {
            context.add_to_context(&RsConsoleOneCommandContext::new(db, &fragment));
        }
    }

    pub fn close(&self, session_id: &str) {
        self.contexts.lock().remove(session_id);
    }

    fn commands_text(&self, session_id: &str) -> Option<String> {
        Some(
            self.contexts
                .lock()
                .get(session_id)?
                .get_all_commands_text(),
        )
    }

    /// The variables declared by the commands of the console.
    pub fn variables(&self, db: &RoverDb, session_id: &str) -> Vec<ConsoleVariable> {
        let Some(text) = self.commands_text(session_id) else {
            return Vec::new();
        };
        let Some(fragment) = repl_fragment(db, &text) else {
            return Vec::new();
        };
        RsPsiStructureViewFactory
            .get_structure_view_builder(RsFileBase::CodeFragment(fragment))
            .create_structure_view_model(None)
            .root()
            .children(db)
            .iter()
            .map(|child| variable(&child.to_structure_view_element(db)))
            .collect()
    }

    /// Completes `code` at `offset` in a function appended to a crate root, after the commands
    /// run so far.
    pub fn complete(
        &self,
        sandbox: &Sandbox,
        session_id: &str,
        code: &str,
        offset: TextSize,
    ) -> Option<lsp::CompletionList> {
        let commands = self.commands_text(session_id)?;
        sandbox.run(|db| {
            let crate_root = any_crate_root(db)?;
            let path = db.file_path(crate_root)?;
            let original = db.file_text(crate_root)?;
            let prefix = format!("{original}\nfn __rover_console__() {{\n{commands}\n");
            let first_line = prefix.matches('\n').count() as u32;
            let text = format!("{prefix}{code}\n}}\n");
            let mut change = Change::new();
            change.set_file_text(path, text);
            db.apply_change(change).ok()?;
            let position = FilePosition {
                file_id: crate_root,
                offset: TextSize::of(prefix.as_str()) + offset,
            };
            let items = match completion::completion(db, position, None)? {
                lsp::CompletionResponse::Array(items) => items,
                lsp::CompletionResponse::List(list) => list.items,
            };
            let shift = |range: &mut lsp::Range| {
                range.start.line = range.start.line.saturating_sub(first_line);
                range.end.line = range.end.line.saturating_sub(first_line);
            };
            let items = items
                .into_iter()
                .map(|mut item| {
                    item.additional_text_edits = None;
                    item.data = None;
                    match &mut item.text_edit {
                        Some(lsp::CompletionTextEdit::Edit(edit)) => shift(&mut edit.range),
                        Some(lsp::CompletionTextEdit::InsertAndReplace(edit)) => {
                            shift(&mut edit.insert);
                            shift(&mut edit.replace);
                        }
                        None => {}
                    }
                    item
                })
                .collect();
            Some(lsp::CompletionList {
                is_incomplete: true,
                items,
            })
        })
    }
}

/// The crate root of the first target of the first package, `findAnyCrateRoot`.
fn any_crate_root(db: &RoverDb) -> Option<FileId> {
    let projects = db.cargo_projects()?;
    let project = projects.all_projects().into_iter().next()?;
    let crate_root = project
        .workspace()?
        .packages()
        .next()?
        .targets()
        .next()?
        .crate_root();
    db.vfs().file_id(&crate_root)
}

fn symbol_kind_name(kind: lsp::SymbolKind) -> &'static str {
    match kind {
        lsp::SymbolKind::FUNCTION | lsp::SymbolKind::METHOD => "function",
        lsp::SymbolKind::STRUCT => "struct",
        lsp::SymbolKind::ENUM => "enum",
        lsp::SymbolKind::ENUM_MEMBER => "variant",
        lsp::SymbolKind::INTERFACE => "trait",
        lsp::SymbolKind::CONSTANT => "constant",
        lsp::SymbolKind::FIELD | lsp::SymbolKind::PROPERTY => "field",
        lsp::SymbolKind::MODULE | lsp::SymbolKind::NAMESPACE => "module",
        lsp::SymbolKind::TYPE_PARAMETER => "typeParameter",
        lsp::SymbolKind::OBJECT => "impl",
        lsp::SymbolKind::CLASS => "type",
        _ => "variable",
    }
}

fn variable(element: &StructureViewElement) -> ConsoleVariable {
    let (name, type_text) = match element.presentable_text.split_once(": ") {
        Some((name, ty)) => (name.to_owned(), ty.to_owned()),
        None => (element.presentable_text.clone(), String::new()),
    };
    ConsoleVariable {
        name,
        kind: element
            .icon
            .map_or("variable", |icon| {
                symbol_kind_name(convert::symbol_kind(icon.kind))
            })
            .to_owned(),
        detail: element
            .location_string
            .clone()
            .unwrap_or_else(|| element.presentable_text.clone()),
        type_text,
        children: element.children.iter().map(variable).collect(),
    }
}
