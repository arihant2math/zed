//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsPsiManager.kt
//!
//! The Rust structure modification tracking. The trackers themselves are the revisions of
//! [`RoverDb`]; [`RsPsiManager`] decides which edits change the Rust structure, i.e. may affect
//! name resolution or type inference outside of function bodies.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::{Mutex, RwLock};
use rover_base::ids::FileId;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::text::TextRange;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::events::{DumbModeChanged, RustPsiChanged, RustStructureChanged, SubscriptionId};
use rover_db::index::SourceRootKind;
use rover_db::{Deps, RoverDb, StructureChange};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::diff_tree::{TreeChange, diff_trees};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::token_type::RS_ITEMS;
use rustc_hash::FxHashMap;

use crate::crate_::CrateGraphService;
use crate::macros::macro_expansion_manager::macro_expansion_manager_if_created;
use crate::psi::element::PsiElement;

/// Decides whether an element may be inside the body of a procedural macro call, in which case
/// whitespace and comment changes matter, `RsProcMacroPsiUtil.canBeInProcMacroCallBody`.
pub type ProcMacroCallBodyCheck = dyn Fn(&SyntaxElement) -> bool + Send + Sync;

/// The service that classifies PSI changes, registered in [`RoverDb`] by
/// [`RsPsiManager::install`].
///
/// The changes are the differences of the old and the new tree (see [`diff_trees`]). A change
/// is a Rust structure modification unless every changed element lies in a place with its own
/// modification tracker (IntelliJ-Rust's `RsModificationTrackerOwner`): the body of a function,
/// as long as the change neither touches nor contains an item or a macro definition, or a macro
/// call, which the macro expansion engine tracks on its own.
#[derive(Default)]
pub struct RsPsiManager {
    is_dumb: AtomicBool,
    is_macro_expansion_mode_new: AtomicBool,
    ignored_files: Mutex<FxHashMap<FileId, u32>>,
    proc_macro_call_body_check: RwLock<Option<Arc<ProcMacroCallBodyCheck>>>,
}

impl RsPsiManager {
    pub fn new() -> RsPsiManager {
        RsPsiManager::default()
    }

    /// Creates the manager, registers it as a service of `db` and installs it as the
    /// structure change classifier of `db`. Also registers the weak handle of `db` through
    /// which listeners and background tasks (e.g. macro expansion) reach the database.
    pub fn install(db: &Arc<RoverDb>) -> Arc<RsPsiManager> {
        db.register_service(Arc::new(Arc::downgrade(db)));
        let manager = Arc::new(RsPsiManager::new());
        manager.is_dumb.store(db.is_dumb_mode(), Ordering::Release);
        db.register_service(manager.clone());
        db.events().subscribe({
            let manager = manager.clone();
            move |event: &DumbModeChanged| manager.is_dumb.store(event.is_dumb, Ordering::Release)
        });
        db.set_structure_change_classifier({
            let manager = manager.clone();
            move |file_id, old_tree, new_tree, _edits| {
                manager.classify_change(file_id, old_tree, new_tree)
            }
        });
        db.set_workspace_file_classifier({
            let db = Arc::downgrade(db);
            move |file_id, source_root| match db.upgrade() {
                Some(db) => is_workspace_file(&db, file_id, source_root),
                None => source_root == SourceRootKind::Workspace,
            }
        });
        manager
    }

    /// A project-global modification tracker that increments on each PSI change that can
    /// affect name resolution or type inference. It is incremented with a change of most types
    /// of PSI elements, excluding function bodies (expressions and statements).
    pub fn rust_structure_modification_tracker<'db>(
        &self,
        db: &'db RoverDb,
    ) -> &'db AtomicModificationCounter {
        db.revisions().rust_structure_tracker()
    }

    /// Like [`RsPsiManager::rust_structure_modification_tracker`], but not incremented by
    /// changes of workspace files.
    pub fn rust_structure_modification_tracker_in_dependencies<'db>(
        &self,
        db: &'db RoverDb,
    ) -> &'db AtomicModificationCounter {
        db.revisions().deps_structure_tracker()
    }

    pub fn inc_rust_structure_modification_count(&self, db: &RoverDb) {
        db.inc_rust_structure_modification_count();
    }

    pub fn subscribe_rust_structure_change(
        &self,
        db: &RoverDb,
        listener: impl Fn(&RustStructureChanged) + Send + Sync + 'static,
    ) -> SubscriptionId {
        db.events().subscribe(listener)
    }

    pub fn subscribe_rust_psi_change(
        &self,
        db: &RoverDb,
        listener: impl Fn(&RustPsiChanged) + Send + Sync + 'static,
    ) -> SubscriptionId {
        db.events().subscribe(listener)
    }

    /// Runs `f` with the changes of `file_id` not treated as Rust structure modifications.
    pub fn with_ignored_psi_events<T>(&self, file_id: FileId, f: impl FnOnce() -> T) -> T {
        struct Guard<'a>(&'a RsPsiManager, FileId);

        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                let mut ignored = self.0.ignored_files.lock();
                if let Some(count) = ignored.get_mut(&self.1) {
                    *count -= 1;
                    if *count == 0 {
                        ignored.remove(&self.1);
                    }
                }
            }
        }

        *self.ignored_files.lock().entry(file_id).or_default() += 1;
        let _guard = Guard(self, file_id);
        f()
    }

    pub fn is_ignore_psi_events(&self, file_id: FileId) -> bool {
        self.ignored_files.lock().contains_key(&file_id)
    }

    /// Set by the macro expansion manager when the new macro expansion engine is enabled, which
    /// tracks changes of macro calls and whitespace in them on its own.
    pub fn set_macro_expansion_mode_new(&self, is_new: bool) {
        self.is_macro_expansion_mode_new
            .store(is_new, Ordering::Release);
    }

    fn is_macro_expansion_mode_new(&self) -> bool {
        self.is_macro_expansion_mode_new.load(Ordering::Acquire)
    }

    /// Set once procedural macro expansion is available.
    pub fn set_proc_macro_call_body_check(&self, check: Option<Arc<ProcMacroCallBodyCheck>>) {
        *self.proc_macro_call_body_check.write() = check;
    }

    fn can_be_in_proc_macro_call_body(&self, element: &SyntaxElement) -> bool {
        self.proc_macro_call_body_check
            .read()
            .as_ref()
            .is_some_and(|check| check(element))
    }

    /// Whether changing `old_tree` (`None` for a new file) into `new_tree` is a Rust structure
    /// modification, see [`RsPsiManager::classify_change`].
    pub fn is_structure_modification(
        &self,
        file_id: FileId,
        old_tree: Option<&SyntaxNode>,
        new_tree: &SyntaxNode,
    ) -> bool {
        self.classify_change(file_id, old_tree, new_tree)
            .is_structural()
    }

    /// The structure change classifier. Like the PSI events of a reparse, the changes are the
    /// differences of the trees.
    ///
    /// A change of local items of a function body (`fn`, `struct`, `enum`, `use` and `const`
    /// items, which are visible only inside the body and contribute to no index the rest of
    /// the crate relies on) is not a Rust structure modification either: it only invalidates
    /// the values computed for the body, the scope of the change.
    pub fn classify_change(
        &self,
        file_id: FileId,
        old_tree: Option<&SyntaxNode>,
        new_tree: &SyntaxNode,
    ) -> StructureChange {
        let Some(old_tree) = old_tree else {
            return StructureChange::Structural;
        };
        if self.is_ignore_psi_events(file_id) {
            return StructureChange::LOCAL;
        }
        let mut scopes: Vec<TextRange> = Vec::new();
        for change in diff_trees(old_tree, new_tree) {
            let (anchor, verdict) = match &change {
                TreeChange::Replaced { old, new } => (
                    parent_or_self(old),
                    self.handle_change(old, false)
                        .max(self.handle_change(new, false)),
                ),
                TreeChange::Deleted { old_parent, old } => {
                    let parent = SyntaxElement::Node(old_parent.clone());
                    (
                        Some(old_parent.clone()),
                        self.handle_change(old, false)
                            .max(self.handle_change(&parent, true)),
                    )
                }
                TreeChange::Inserted {
                    old_parent, new, ..
                } => (Some(old_parent.clone()), self.handle_change(new, false)),
            };
            match verdict {
                Verdict::Local => {}
                Verdict::LocalItems => {
                    let Some(scope) = anchor.as_ref().and_then(function_body_range) else {
                        return StructureChange::Structural;
                    };
                    if !scopes.contains(&scope) {
                        scopes.push(scope);
                    }
                }
                Verdict::Structural => return StructureChange::Structural,
            }
        }
        StructureChange::Local { scopes }
    }

    fn handle_change(&self, element: &SyntaxElement, is_children_change: bool) -> Verdict {
        let is_whitespace_or_comment = is_whitespace_or_comment(element);
        if is_whitespace_or_comment && !self.is_macro_expansion_mode_new() {
            // Whitespace/comment changes are meaningful if new macro expansion engine is used
            return Verdict::Local;
        }
        self.update_modification_count(element, is_children_change, is_whitespace_or_comment)
    }

    fn update_modification_count(
        &self,
        element: &SyntaxElement,
        is_children_change: bool,
        is_whitespace_or_comment: bool,
    ) -> Verdict {
        // We find the nearest parent item or macro call (because macro call can produce
        // items). If it has its own modification tracker, the change is local to it.
        let is_dumb = self.is_dumb.load(Ordering::Acquire);
        let owner = if is_dumb {
            None
        } else {
            find_modification_tracker_owner(element, !is_children_change)
        };

        // Whitespace/comment changes are meaningful for macros only (b/c they affect range
        // mappings and body hashes)
        if is_whitespace_or_comment {
            let is_macro = owner.as_ref().is_some_and(|owner| {
                matches!(
                    kind(owner),
                    SyntaxKind::MACRO_CALL | SyntaxKind::MACRO | SyntaxKind::MACRO_2
                )
            });
            if !is_macro && !self.can_be_in_proc_macro_call_body(element) {
                return Verdict::Local;
            }
        }

        // Changes of items inside a function, like `fn foo() { struct Bar; }`, are local to
        // the function body as long as the items can't be seen outside of it
        let local_items_or_structural = || {
            if !is_dumb && is_local_item_change(element, is_children_change) {
                Verdict::LocalItems
            } else {
                Verdict::Structural
            }
        };
        let Some(owner) = owner else {
            return local_items_or_structural();
        };
        if !inc_modification_count(&owner, element, is_children_change) {
            return match kind(&owner) {
                SyntaxKind::FUNCTION => local_items_or_structural(),
                _ => Verdict::Structural,
            };
        }
        if kind(&owner) == SyntaxKind::MACRO_CALL
            && (!self.is_macro_expansion_mode_new() || !is_top_level_expansion(&owner))
        {
            return self.update_modification_count(&SyntaxElement::Node(owner), false, false);
        }
        Verdict::Local
    }
}

/// How far the change of an element reaches, in increasing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    /// The change is local to the owner of its modification tracker.
    Local,
    /// The change touches local items of a function body.
    LocalItems,
    /// A Rust structure modification.
    Structural,
}

/// The registered [`RsPsiManager`].
pub fn rust_psi_manager(db: &RoverDb) -> Arc<RsPsiManager> {
    db.service::<RsPsiManager>()
}

/// See [`RsPsiManager::rust_structure_modification_tracker`].
pub fn rust_structure_modification_tracker(db: &RoverDb) -> &AtomicModificationCounter {
    db.revisions().rust_structure_tracker()
}

/// The dependency of values cached for `element`: the Rust structure of workspace files for
/// elements of workspace crates (macro expansions included: they belong to the crate they were
/// expanded in and refer to its items), the Rust structure of dependencies for other
/// elements, and any change for elements injected into other files (whose changes are only
/// seen as changes of the host file).
pub fn rust_structure_or_any_psi_modification_tracker(
    db: &RoverDb,
    element: &impl PsiElement,
) -> Deps {
    let Some(file) = element.containing_file(db) else {
        return Deps::DEPS_STRUCTURE;
    };
    let is_injected = file
        .psi()
        .as_ast()
        .is_some_and(|root| matches!(root.syntax().origin(), TreeOrigin::Doctest { .. }));
    if is_injected {
        return Deps::PSI_ANY;
    }
    let Some(file) = file.rs_file_skipping_code_fragments(db) else {
        return Deps::DEPS_STRUCTURE;
    };
    match file.file_id() {
        Some(file_id) if is_workspace_file(db, file_id, db.source_root(file_id)) => {
            Deps::RUST_STRUCTURE
        }
        Some(_) => Deps::DEPS_STRUCTURE,
        // An in-memory file, like the expansion of a macro call in a function body, belongs
        // to the crate of its context
        None => match file.psi().context(db) {
            Some(context) if context.tree_id() != file.tree_id() => {
                rust_structure_or_any_psi_modification_tracker(db, &context)
            }
            _ => Deps::DEPS_STRUCTURE,
        },
    }
}

/// Whether a Rust structure modification of `file_id` only changes the workspace,
/// `RsPsiManagerImpl.isWorkspaceFile`: macro expansions belong to the crate they were expanded
/// in, other files to the workspace if their source root is the workspace.
fn is_workspace_file(db: &RoverDb, file_id: FileId, source_root: SourceRootKind) -> bool {
    if source_root != SourceRootKind::MacroExpansion {
        return source_root == SourceRootKind::Workspace;
    }
    let Some(crate_id) = macro_expansion_manager_if_created(db)
        .and_then(|manager| manager.get_crate_for_expansion_file(db, file_id))
    else {
        return false;
    };
    db.try_service::<dyn CrateGraphService>()
        .and_then(|crate_graph| crate_graph.find_crate_by_id(db, crate_id))
        .is_some_and(|crate_| crate_.origin() == PackageOrigin::Workspace)
}

fn kind(node: &SyntaxNode) -> SyntaxKind {
    SyntaxKind::from_raw(node.kind()).unwrap_or(SyntaxKind::ERROR)
}

fn is_whitespace_or_comment(element: &SyntaxElement) -> bool {
    match element {
        SyntaxElement::Token(token) => {
            SyntaxKind::from_raw(token.kind()).is_some_and(SyntaxKind::is_trivia)
        }
        SyntaxElement::Node(_) => false,
    }
}

/// The nearest item, macro call or macro definition containing `element` (or `element`
/// itself unless `strict`) if it has its own modification tracker,
/// `findModificationTrackerOwner`.
fn find_modification_tracker_owner(element: &SyntaxElement, strict: bool) -> Option<SyntaxNode> {
    let start = match element {
        SyntaxElement::Node(node) if !strict => Some(node.clone()),
        SyntaxElement::Node(node) => node.parent(),
        SyntaxElement::Token(token) => token.parent(),
    };
    let owner = start?.ancestors().find(|node| {
        RS_ITEMS.contains(node.kind())
            || matches!(kind(node), SyntaxKind::MACRO_CALL | SyntaxKind::MACRO)
    })?;
    matches!(
        kind(&owner),
        SyntaxKind::FUNCTION | SyntaxKind::MACRO_CALL | SyntaxKind::MACRO | SyntaxKind::MACRO_2
    )
    .then_some(owner)
}

/// `RsModificationTrackerOwner.incModificationCount`: whether the change of `element` is local
/// to `owner`. Functions own changes inside their body that do not involve items or macro
/// definitions; macro calls own all changes inside them unless they are inside `include!`;
/// changes of macro definitions are always Rust structure modifications.
fn inc_modification_count(
    owner: &SyntaxNode,
    element: &SyntaxElement,
    is_children_change: bool,
) -> bool {
    match kind(owner) {
        SyntaxKind::FUNCTION => {}
        SyntaxKind::MACRO_CALL => {
            return !owner.ancestors().any(|it| {
                kind(&it) == SyntaxKind::MACRO_CALL && macro_name(&it).as_deref() == Some("include")
            });
        }
        _ => return false,
    }
    let Some(block) = owner
        .children()
        .find(|child| kind(child) == SyntaxKind::BLOCK)
    else {
        return false;
    };
    let is_in_block = match element {
        SyntaxElement::Node(node) => node.ancestors().any(|it| it == block),
        SyntaxElement::Token(token) => token.parent_ancestors().any(|it| it == block),
    };
    // The inserted or removed children of a children change are classified on their own
    let has_items = match element {
        SyntaxElement::Node(node) if !is_children_change => {
            node.descendants().any(|it| is_item(&it))
        }
        _ => false,
    };
    is_in_block && !has_items
}

fn is_item(node: &SyntaxNode) -> bool {
    RS_ITEMS.contains(node.kind()) || kind(node) == SyntaxKind::MACRO
}

/// Whether `node` is the body of a function.
fn is_function_body(node: &SyntaxNode) -> bool {
    kind(node) == SyntaxKind::BLOCK
        && node
            .parent()
            .is_some_and(|parent| kind(&parent) == SyntaxKind::FUNCTION)
}

/// The range of the body of the innermost function containing `node` (or being `node`).
fn function_body_range(node: &SyntaxNode) -> Option<TextRange> {
    node.ancestors()
        .find(is_function_body)
        .map(|body| body.text_range())
}

/// Whether the change of `element` only touches local items of a function body that can't be
/// seen outside of the body: every item containing the element up to the body, and every item
/// in the element (unless only its children changed), is a [local item](is_local_item).
fn is_local_item_change(element: &SyntaxElement, is_children_change: bool) -> bool {
    if let SyntaxElement::Node(node) = element
        && !is_children_change
        && !node
            .descendants()
            .all(|it| !is_item(&it) || is_local_item(&it))
    {
        return false;
    }
    let Some(start) = parent_or_self(element) else {
        return false;
    };
    for node in start.ancestors() {
        if is_function_body(&node) {
            return true;
        }
        if is_item(&node) && !is_local_item(&node) {
            return false;
        }
    }
    false
}

/// Attributes that neither make items visible outside of a function body nor produce impls,
/// unlike derives, attribute macros, `#[macro_export]` or `#[lang]`.
const LOCAL_ITEM_ATTRIBUTES: &[&str] = &[
    "allow",
    "warn",
    "deny",
    "forbid",
    "expect",
    "deprecated",
    "doc",
    "inline",
    "cold",
    "must_use",
    "track_caller",
    "repr",
    "non_exhaustive",
    "rustfmt",
    "clippy",
];

/// Whether `item` is an item whose changes are local to the function body containing it: a
/// function, struct, union, enum, constant or use item without aliases (which feed the alias
/// index of impl lookup), without attributes that may produce impls or exported items.
fn is_local_item(item: &SyntaxNode) -> bool {
    let is_local_kind = match kind(item) {
        SyntaxKind::FUNCTION
        | SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::CONSTANT => true,
        SyntaxKind::USE_ITEM => !item.descendants().any(|it| kind(&it) == SyntaxKind::ALIAS),
        _ => false,
    };
    is_local_kind
        && item
            .children()
            .filter(|child| kind(child) == SyntaxKind::OUTER_ATTR)
            .all(|attr| {
                attribute_name(&attr).is_some_and(|name| LOCAL_ITEM_ATTRIBUTES.contains(&&*name))
            })
}

/// The first segment of the path of an attribute, e.g. `rustfmt` for `#[rustfmt::skip]`.
fn attribute_name(attr: &SyntaxNode) -> Option<String> {
    let meta = attr
        .children()
        .find(|child| kind(child) == SyntaxKind::META_ITEM)?;
    let path = meta
        .children()
        .find(|child| kind(child) == SyntaxKind::PATH)?;
    let first = path
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .find(|token| SyntaxKind::from_raw(token.kind()) == Some(SyntaxKind::IDENTIFIER))?;
    Some(first.text().to_owned())
}

/// The node itself, the parent of a token.
fn parent_or_self(element: &SyntaxElement) -> Option<SyntaxNode> {
    match element {
        SyntaxElement::Node(node) => Some(node.clone()),
        SyntaxElement::Token(token) => token.parent(),
    }
}

/// `RsMacroCall.macroName`: the reference name of the path of the macro call.
fn macro_name(call: &SyntaxNode) -> Option<String> {
    call.children()
        .find(|child| kind(child) == SyntaxKind::PATH)?
        .children_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .find(|token| SyntaxKind::from_raw(token.kind()) == Some(SyntaxKind::IDENTIFIER))
        .map(|token| token.text().to_owned())
}

/// `RsMacroCall.isTopLevelExpansion`: whether the macro call is an item of a module.
fn is_top_level_expansion(call: &SyntaxNode) -> bool {
    call.parent()
        .is_some_and(|parent| matches!(kind(&parent), SyntaxKind::FILE | SyntaxKind::MOD_ITEM))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use rover_base::text::{TextRange, TextSize};
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_syntax::text_edit::TextEdit;

    use super::*;
    use crate::psi::element::test_utils::*;

    fn setup(text: &str) -> (Arc<RoverDb>, Arc<RsPsiManager>, FileId) {
        let db = Arc::new(db_with_stubs());
        let manager = RsPsiManager::install(&db);
        let file = add_file(&db, "/main.rs", text);
        (db, manager, file)
    }

    /// Replaces the first occurrence of `from` with `to` and reports whether the Rust
    /// structure changed.
    fn edit(db: &RoverDb, file: FileId, from: &str, to: &str) -> bool {
        let text = db.file_text(file).unwrap();
        let start = text.find(from).unwrap() as u32;
        let range = TextRange::at(TextSize::new(start), TextSize::of(from));
        let before = db.revisions().rust_structure_rev();
        let applied = db
            .apply_change(
                Change::new()
                    .edit_file(file, TextEdit::replace(range, to))
                    .clone(),
            )
            .unwrap();
        assert_eq!(
            applied.rust_structure_changed,
            db.revisions().rust_structure_rev() != before
        );
        applied.rust_structure_changed
    }

    const TEXT: &str = "\
struct S { a: i32 }
const C: i32 = 1 + 2;
fn foo(x: i32) -> i32 {
    let y = x + 1; // comment
    let f = |z| z * 2;
    bar!(y);
    y
}
macro_rules! m { () => {} }
m!();
";

    #[test]
    fn edits_inside_function_bodies_are_not_structural() {
        let (db, _manager, file) = setup(TEXT);
        assert!(!edit(&db, file, "x + 1", "x + 2"));
        assert!(!edit(&db, file, "z * 2", "z * 3"));
        assert!(!edit(&db, file, "bar!(y)", "bar!(y, 1)"));
        assert!(!edit(&db, file, "    y\n}", "    y + 1\n}"));
        assert!(!edit(&db, file, "let y", "let mut y"));
        assert!(!edit(&db, file, "    let f", "    let g = 1;\n    let f"));
        assert!(!edit(&db, file, "    let f", "    \n    let f"));
        assert!(!edit(&db, file, "// comment", "// another comment"));
        assert!(!edit(&db, file, "    let g = 1;\n", ""));
    }

    const LOCAL_ITEMS: &str = "\
struct S;
fn outer(s: S) -> i32 {
    struct Local { a: i32 }
    fn helper(l: Local) -> i32 { l.a }
    use std::mem;
    let x = 1;
    let y = 2;
    helper(Local { a: x + y })
}
";

    #[test]
    fn edits_of_local_items_are_local_to_the_function_body() {
        let (db, _manager, file) = setup(LOCAL_ITEMS);
        let body_scope = || {
            let root = db.rust_syntax(file).unwrap();
            let body = root
                .descendants()
                .find(is_function_body)
                .unwrap()
                .text_range();
            StructureChange::Local { scopes: vec![body] }
        };
        let classify = |from: &str, to: &str| {
            let manager = rust_psi_manager(&db);
            let old = db.rust_syntax(file).unwrap();
            let text = db.file_text(file).unwrap().replacen(from, to, 1);
            let new = rover_syntax::parser::parse_file(&text, file).syntax_node();
            manager.classify_change(file, Some(&old), &new)
        };

        assert_eq!(classify("x + y", "x - y"), StructureChange::LOCAL);
        assert_eq!(classify("a: i32 }", "a: u32 }"), body_scope());
        assert_eq!(classify("l: Local", "l: &Local"), body_scope());

        assert!(!edit(&db, file, "let x = 1;", "let x = 10;"));
        assert!(!edit(&db, file, "    let y = 2;\n", ""));
        assert!(!edit(&db, file, "l.a }", "l.a + 1 }"));
        assert!(!edit(&db, file, "a: i32 }", "a: u32 }"));
        assert!(!edit(&db, file, "a: u32 }", "a: u32, b: u8 }"));
        assert!(!edit(
            &db,
            file,
            "    let x",
            "    struct Inner;\n    let x"
        ));
        assert!(!edit(&db, file, "    struct Inner;\n", ""));
        assert!(!edit(
            &db,
            file,
            "    let x",
            "    fn inner() -> u8 { 0 }\n    let x"
        ));
        assert!(!edit(
            &db,
            file,
            "    let x",
            "    enum E { A }\n    const C: E = E::A;\n    let x"
        ));
        assert!(!edit(&db, file, "use std::mem;", "use std::{mem, ptr};"));
        assert!(!edit(
            &db,
            file,
            "    struct Local",
            "    #[allow(dead_code)]\n    struct Local"
        ));

        assert!(edit(
            &db,
            file,
            "    struct Local",
            "    #[derive(Debug)]\n    struct Local"
        ));
        assert!(edit(
            &db,
            file,
            "    let x",
            "    impl S { fn f(&self) {} }\n    let x"
        ));
        assert!(edit(&db, file, "fn f(&self) {}", "fn g(&self) {}"));
        assert!(edit(&db, file, "    let x", "    trait T {}\n    let x"));
        assert!(edit(
            &db,
            file,
            "use std::{mem, ptr};",
            "use std::mem as m;"
        ));
        assert!(edit(&db, file, "    let x", "    mod m {}\n    let x"));
        assert!(edit(&db, file, "s: S", "s: &S"));
        assert!(edit(&db, file, "struct S;", "struct S(u8);"));
    }

    #[test]
    fn edits_of_local_items_in_dumb_mode_are_structural() {
        let (db, _manager, file) = setup(LOCAL_ITEMS);
        db.set_dumb_mode(true);
        assert!(edit(&db, file, "a: i32 }", "a: u32 }"));
    }

    #[test]
    fn structural_edits() {
        let (db, _manager, file) = setup(TEXT);
        assert!(edit(&db, file, "a: i32", "a: u32"));
        assert!(edit(&db, file, "1 + 2", "1 + 3"));
        assert!(edit(&db, file, "x: i32", "x: u32"));
        assert!(edit(&db, file, "-> i32", "-> u32"));
        assert!(edit(
            &db,
            file,
            "    let f",
            "    macro_rules! n { () => {} }\n    let f"
        ));
        assert!(edit(&db, file, "m!();", "m!(1);"));
        assert!(edit(&db, file, "fn foo", "fn foo2"));
        assert!(!edit(&db, file, "struct S", "struct  S"));
    }

    #[test]
    fn macro_definitions_and_new_macro_expansion_mode() {
        let (db, manager, file) = setup(TEXT);
        assert!(edit(&db, file, "() => {}", "() => { 1 }"));
        assert!(edit(&db, file, "m!();", "m!(2);"));
        manager.set_macro_expansion_mode_new(true);
        assert!(!edit(&db, file, "m!(2);", "m!(3);"));
        assert!(!edit(&db, file, "bar!(y)", "bar!(y, 2)"));
        assert!(!edit(&db, file, "struct S", "struct  S"));
        assert!(!edit(&db, file, "m!(3)", "m!(3 )"));
    }

    #[test]
    fn dumb_mode_and_ignored_events() {
        let (db, manager, file) = setup(TEXT);
        db.set_dumb_mode(true);
        assert!(edit(&db, file, "x + 1", "x + 2"));
        db.set_dumb_mode(false);
        assert!(!edit(&db, file, "x + 2", "x + 3"));
        assert!(!manager.with_ignored_psi_events(file, || {
            assert!(manager.is_ignore_psi_events(file));
            edit(&db, file, "a: i32", "a: u32")
        }));
        assert!(!manager.is_ignore_psi_events(file));
        assert!(edit(&db, file, "a: u32", "a: u64"));
    }

    #[test]
    fn new_files_and_events() {
        let (db, manager, file) = setup(TEXT);
        assert!(Arc::ptr_eq(&rust_psi_manager(&db), &manager));
        let structure_changes = Arc::new(AtomicUsize::new(0));
        manager.subscribe_rust_structure_change(&db, {
            let structure_changes = structure_changes.clone();
            move |_| {
                structure_changes.fetch_add(1, Ordering::Relaxed);
            }
        });
        let psi_changes = Arc::new(Mutex::new(Vec::new()));
        manager.subscribe_rust_psi_change(&db, {
            let psi_changes = psi_changes.clone();
            move |event: &RustPsiChanged| psi_changes.lock().push(event.is_structure_modification)
        });
        let before = manager.rust_structure_modification_tracker(&db).get();
        edit(&db, file, "x + 1", "x + 2");
        assert_eq!(
            manager.rust_structure_modification_tracker(&db).get(),
            before
        );
        add_file(&db, "/other.rs", "fn other() {}");
        assert!(manager.rust_structure_modification_tracker(&db).get() > before);
        assert_eq!(structure_changes.load(Ordering::Relaxed), 1);
        assert_eq!(*psi_changes.lock(), [false, true]);
        let deps = manager
            .rust_structure_modification_tracker_in_dependencies(&db)
            .get();
        db.apply_change(
            Change::new()
                .set_file_text(VfsPath::new_memory("/other.rs"), "fn other2() {}")
                .clone(),
        )
        .unwrap();
        assert_eq!(
            manager
                .rust_structure_modification_tracker_in_dependencies(&db)
                .get(),
            deps
        );
    }

    #[test]
    fn modification_tracker_of_elements() {
        use rover_syntax::generated::nodes::RsFunction;

        use crate::psi::rs_code_fragment::RsCodeFragment;

        let (db, _manager, file) = setup(TEXT);
        let function = first_stub::<RsFunction>(&db, file);
        assert_eq!(
            rust_structure_or_any_psi_modification_tracker(&db, &function),
            Deps::RUST_STRUCTURE
        );
        let fragment = RsCodeFragment::new_expression("x", function.into(), None);
        assert_eq!(
            rust_structure_or_any_psi_modification_tracker(&db, &fragment.expr().unwrap()),
            Deps::RUST_STRUCTURE
        );
    }
}
