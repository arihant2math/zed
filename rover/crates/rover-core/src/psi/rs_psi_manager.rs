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
use rover_base::text::{TextRange, TextSize};
use rover_db::edit::text_diff;
use rover_db::events::{DumbModeChanged, RustPsiChanged, RustStructureChanged, SubscriptionId};
use rover_db::index::SourceRootKind;
use rover_db::{Deps, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_type::RS_ITEMS;
use rustc_hash::FxHashMap;

use crate::psi::element::PsiElement;

/// Decides whether an element may be inside the body of a procedural macro call, in which case
/// whitespace and comment changes matter, `RsProcMacroPsiUtil.canBeInProcMacroCallBody`.
pub type ProcMacroCallBodyCheck = dyn Fn(&SyntaxElement) -> bool + Send + Sync;

/// The service that classifies PSI changes, registered in [`RoverDb`] by
/// [`RsPsiManager::install`].
///
/// A change is a Rust structure modification unless every changed element lies in a place with
/// its own modification tracker (IntelliJ-Rust's `RsModificationTrackerOwner`): the body of a
/// function, as long as the change neither touches nor contains an item or a macro definition,
/// or a macro call or macro definition, which the macro expansion engine tracks on its own.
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
            move |file_id, old_tree, new_tree, edits| {
                manager.is_structure_modification(file_id, old_tree, new_tree, edits)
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

    /// The structure change classifier: whether changing `old_tree` (`None` for a new file)
    /// into `new_tree` by `edits` (applied in order) is a Rust structure modification.
    pub fn is_structure_modification(
        &self,
        file_id: FileId,
        old_tree: Option<&SyntaxNode>,
        new_tree: &SyntaxNode,
        edits: &[TextEdit],
    ) -> bool {
        let Some(old_tree) = old_tree else {
            return true;
        };
        if self.is_ignore_psi_events(file_id) {
            return false;
        }
        changed_ranges(old_tree, new_tree, edits)
            .into_iter()
            .any(|(old, new)| {
                // The replaced or removed element of the old tree, then the replacing or added
                // element of the new tree (the parent the element was removed from, for removals).
                let before = !old.is_empty() && {
                    let (element, is_children_change) = changed_element(old_tree, old);
                    self.handle_change(&element, is_children_change)
                };
                before || {
                    let (element, is_children_change) = if new.is_empty() {
                        let element = new_tree.covering_element(new);
                        let parent = match element {
                            SyntaxElement::Node(node) => node,
                            SyntaxElement::Token(token) => {
                                token.parent().expect("invariant: tokens have parents")
                            }
                        };
                        (SyntaxElement::Node(parent), true)
                    } else {
                        changed_element(new_tree, new)
                    };
                    self.handle_change(&element, is_children_change)
                }
            })
    }

    fn handle_change(&self, element: &SyntaxElement, is_children_change: bool) -> bool {
        let is_whitespace_or_comment = is_whitespace_or_comment(element);
        if is_whitespace_or_comment && !self.is_macro_expansion_mode_new() {
            // Whitespace/comment changes are meaningful if new macro expansion engine is used
            return false;
        }
        self.update_modification_count(element, is_children_change, is_whitespace_or_comment)
    }

    fn update_modification_count(
        &self,
        element: &SyntaxElement,
        is_children_change: bool,
        is_whitespace_or_comment: bool,
    ) -> bool {
        // We find the nearest parent item or macro call (because macro call can produce
        // items). If it has its own modification tracker, the change is local to it. Changes
        // of items inside a function, like `fn foo() { struct Bar; }`, are structural: they
        // are rare, and tracking them locally would be much more difficult.
        let owner = if self.is_dumb.load(Ordering::Acquire) {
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
                return false;
            }
        }

        let Some(owner) = owner else {
            return true;
        };
        if !inc_modification_count(&owner, element) {
            return true;
        }
        if kind(&owner) == SyntaxKind::MACRO_CALL
            && (!self.is_macro_expansion_mode_new() || !is_top_level_expansion(&owner))
        {
            return self.update_modification_count(&SyntaxElement::Node(owner), false, false);
        }
        false
    }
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
/// elements of the workspace, the Rust structure of dependencies for other elements, and any
/// change for elements injected into other files (whose changes are only seen as changes of
/// the host file).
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
    match file
        .rs_file_skipping_code_fragments(db)
        .and_then(|file| file.file_id())
    {
        Some(file_id) if db.source_root(file_id) == SourceRootKind::Workspace => {
            Deps::RUST_STRUCTURE
        }
        _ => Deps::DEPS_STRUCTURE,
    }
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

/// The ranges changed by `edits` in the old and in the new tree. Like the tree diff IntelliJ
/// runs after a reparse, every change is narrowed to the text that actually differs.
fn changed_ranges(
    old_tree: &SyntaxNode,
    new_tree: &SyntaxNode,
    edits: &[TextEdit],
) -> Vec<(TextRange, TextRange)> {
    let old_text = old_tree.text();
    let diff;
    let edit = match edits {
        [edit] => edit,
        _ => {
            diff = text_diff(&old_text, &new_tree.text());
            &diff
        }
    };
    let mut shift = 0i64;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let new_start = i64::from(u32::from(indel.delete.start())) + shift;
        let new_start = TextSize::new(u32::try_from(new_start).unwrap_or_default());
        let inserted = TextSize::of(indel.insert.as_str());
        shift += i64::from(u32::from(inserted)) - i64::from(u32::from(indel.delete.len()));
        let Some(deleted) = old_text.get(std::ops::Range::<usize>::from(indel.delete)) else {
            continue;
        };
        let (prefix, suffix) = common_affixes(deleted, &indel.insert);
        if deleted.len() == indel.insert.len() && prefix == deleted.len() {
            continue;
        }
        let old = TextRange::new(
            indel.delete.start() + offset(prefix),
            indel.delete.end() - offset(suffix),
        );
        let new = TextRange::new(
            new_start + offset(prefix),
            new_start + inserted - offset(suffix),
        );
        ranges.push((old, new));
    }
    ranges
}

/// The lengths of the longest common prefix of `old` and `new`, and of the longest common
/// suffix of the rest.
fn common_affixes(old: &str, new: &str) -> (usize, usize) {
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((index, _), _)| index);
    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .scan(0, |len, char_len| {
            *len += char_len;
            Some(*len)
        })
        .take_while(|len| *len <= max_suffix)
        .last()
        .unwrap_or(0);
    (prefix, suffix)
}

fn offset(len: usize) -> TextSize {
    TextSize::new(u32::try_from(len).unwrap_or(u32::MAX))
}

/// The element a change of `range` replaced, and whether the change is a change of its
/// children rather than of the element itself.
fn changed_element(tree: &SyntaxNode, range: TextRange) -> (SyntaxElement, bool) {
    let element = tree.covering_element(range);
    let is_children_change =
        matches!(&element, SyntaxElement::Node(node) if node.text_range() != range);
    (element, is_children_change)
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
/// definitions; macro calls and macro definitions own all changes inside them.
fn inc_modification_count(owner: &SyntaxNode, element: &SyntaxElement) -> bool {
    if kind(owner) != SyntaxKind::FUNCTION {
        return true;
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
    let has_items = match element {
        SyntaxElement::Node(node) => node
            .descendants()
            .any(|it| RS_ITEMS.contains(it.kind()) || kind(&it) == SyntaxKind::MACRO),
        SyntaxElement::Token(_) => false,
    };
    is_in_block && !has_items
}

/// `RsMacroCall.isTopLevelExpansion`: whether the macro call is an item of a module.
fn is_top_level_expansion(call: &SyntaxNode) -> bool {
    call.parent()
        .is_some_and(|parent| matches!(kind(&parent), SyntaxKind::FILE | SyntaxKind::MOD_ITEM))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use rover_base::vfs::VfsPath;
    use rover_db::Change;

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

    #[test]
    fn structural_edits() {
        let (db, _manager, file) = setup(TEXT);
        assert!(edit(&db, file, "a: i32", "a: u32"));
        assert!(edit(&db, file, "1 + 2", "1 + 3"));
        assert!(edit(&db, file, "x: i32", "x: u32"));
        assert!(edit(&db, file, "-> i32", "-> u32"));
        assert!(edit(&db, file, "    let f", "    struct Inner;\n    let f"));
        assert!(edit(&db, file, "    struct Inner;\n", ""));
        assert!(edit(&db, file, "    let f", "    fn inner() {}\n    let f"));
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
        assert!(!edit(&db, file, "() => {}", "() => { 1 }"));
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
