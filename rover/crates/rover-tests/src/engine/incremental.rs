//! Values cached across edits must not hand out nodes of an earlier version of a file.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiElement;
use rover_core::psi::ext::{PsiElementExt, RsElementExt, RsReferenceElement};
use rover_db::{Change, RoverDb};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::text_edit::TextEdit;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::RsTestBase;

use crate::engine::RoverEngine;
use crate::engine::resolve::innermost_at;

fn offset_of(db: &RoverDb, file: FileId, needle: &str, nth: usize) -> TextSize {
    let text = db.file_text(file).unwrap();
    let (offset, _) = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("no `{needle}` #{nth} in\n{text}"));
    TextSize::new(offset as u32)
}

/// The function the method call `.name(` resolves to, which must exist in the current
/// version of its file.
fn resolve_method(db: &RoverDb, file: FileId, name: &str, nth: usize) -> NodeKey {
    let offset = offset_of(db, file, &format!(".{name}("), nth) + TextSize::new(1);
    let element = innermost_at(db, file, offset, |it| it.is_reference_element())
        .unwrap()
        .expect("a reference element");
    let target = element
        .reference(db)
        .and_then(|it| it.resolve(db))
        .unwrap_or_else(|| panic!("`.{name}(` #{nth} is unresolved"));
    let syntax = target
        .psi()
        .try_syntax(db)
        .unwrap_or_else(|| panic!("`.{name}(` #{nth} resolves to the stale {target:?}"));
    syntax.node_key()
}

fn function(db: &RoverDb, file: FileId, name: &str) -> NodeKey {
    let offset = offset_of(db, file, &format!("fn {name}"), 0);
    innermost_at(db, file, offset, |it| it.kind() == SyntaxKind::FUNCTION)
        .unwrap()
        .expect("a function")
        .node_key()
}

fn edit(db: &RoverDb, file: FileId, edit: TextEdit) {
    db.apply_change(Change::new().edit_file(file, edit).clone())
        .unwrap();
}

/// Edits a function body so that the items after it move, then reverts the edit, resolving
/// method calls of moved methods from the edited file and from another file after each step.
#[test]
fn body_edits_do_not_leave_stale_nodes_in_caches() {
    RsTestBase::new().run_with_hooks(Arc::new(RoverEngine::new()), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(
            "
            //- main.rs
            mod b;
            pub struct State { items: u32 }
            pub fn make() -> State {
                let state = State { items: 0 };
                let _ = state.len();
                identity(state)
            }
            fn identity(state: State) -> State { state }
            impl State {
                pub fn len(&self) -> u32 { self.items }
            }
            //- b.rs
            use crate::State;
            pub fn twice(state: &State) -> u32 { state.len() + state.len() }
            ",
        ));
        let db = fixture.db().clone();
        let main = fixture.find_file_in_temp_dir("main.rs").unwrap();
        let b = fixture.find_file_in_temp_dir("b.rs").unwrap();
        let check = || {
            let len = function(&db, main, "len");
            assert_eq!(resolve_method(&db, main, "len", 0), len);
            assert_eq!(resolve_method(&db, b, "len", 0), len);
            assert_eq!(resolve_method(&db, b, "len", 1), len);
        };
        check();

        let call = TextRange::at(offset_of(&db, main, "identity(state)", 0), TextSize::new(8));
        edit(&db, main, TextEdit::delete(call));
        check();

        edit(&db, main, TextEdit::insert(call.start(), "identity"));
        check();
    });
}
