//! Edits inside function bodies stay local to the body: they don't change the Rust structure,
//! and the macro calls of the body are neither expanded nor parsed again.

use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::openapiext::set_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::macros::macro_expansion_manager::PRESERVED_MEMORY_EXPANSIONS;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{AnyRsInferenceContextOwner, RsReferenceElement};
use rover_core::types::extensions::self_inference_result;
use rover_db::{Change, PreservedStats, RoverDb};
use rover_ide::annotator::{ALL_ANNOTATORS, EnabledAnnotators};
use rover_ide::framework::{
    AnnotationHolder, AnnotationSession, Annotator, HighlightSeverity, annotate_tree,
    annotator_colors,
};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEdit;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::RsTestBase;

use crate::engine::RoverEngine;
use crate::engine::resolve::innermost_at;
use crate::engine::types::untypified_expressions;

const MACRO_CALLS: usize = 100;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn offset_of(db: &RoverDb, file: FileId, needle: &str) -> TextSize {
    let text = db.file_text(file).unwrap();
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("no `{needle}` in\n{text}"));
    TextSize::new(offset as u32)
}

fn replace(db: &RoverDb, file: FileId, from: &str, to: &str) -> bool {
    let range = TextRange::at(offset_of(db, file, from), TextSize::of(from));
    let structure = db.revisions().rust_structure_rev();
    db.apply_change(
        Change::new()
            .edit_file(file, TextEdit::replace(range, to))
            .clone(),
    )
    .unwrap();
    db.revisions().rust_structure_rev() != structure
}

fn infer_function(db: &RoverDb, file: FileId, name: &str) {
    let offset = offset_of(db, file, &format!("fn {name}"));
    let function = innermost_at(db, file, offset, |it| it.kind() == SyntaxKind::FUNCTION)
        .unwrap()
        .expect("a function");
    let function = PsiNode::<RsFunction>::from_psi_node(function).unwrap();
    self_inference_result(db, &AnyRsInferenceContextOwner::from(function));
}

fn expansion_stats(db: &RoverDb) -> PreservedStats {
    db.caches().preserved().stats(PRESERVED_MEMORY_EXPANSIONS)
}

/// A function with [`MACRO_CALLS`] macro calls, a quarter of them with equal arguments.
fn many_macros_fixture() -> String {
    let mut calls = String::new();
    for index in 0..MACRO_CALLS {
        let argument = if index % 4 == 0 { 0 } else { index };
        writeln!(calls, "            total += add!({argument}, total);").unwrap();
    }
    format!(
        "
        //- main.rs
        macro_rules! add {{
            ($a:expr, $b:expr) => {{ $a + $b }};
        }}
        struct Unrelated;
        fn many_macros() -> i32 {{
            let mut total = 0;
{calls}            let x = 1 + 2;
            total + x
        }}
        fn other() -> i32 {{ add!(1, 2) }}
        "
    )
}

#[test]
fn local_macro_expansions_survive_edits_outside_and_inside_the_function() {
    RsTestBase::new().run_with_hooks(engine(), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(&many_macros_fixture()));
        let db = fixture.db().clone();
        let main = fixture.find_file_in_temp_dir("main.rs").unwrap();

        infer_function(&db, main, "many_macros");
        infer_function(&db, main, "other");
        assert!(untypified_expressions(&db, main).unwrap().is_empty());
        let initial = expansion_stats(&db);
        assert_eq!(initial.misses, MACRO_CALLS as u64 + 1);

        // A top-level edit is a structure modification, still all the expansions are reused
        assert!(replace(
            &db,
            main,
            "struct Unrelated;",
            "struct Unrelated(u8);"
        ));
        infer_function(&db, main, "many_macros");
        let after_top_level_edit = expansion_stats(&db);
        assert_eq!(after_top_level_edit.misses, initial.misses);
        assert_eq!(after_top_level_edit.hits - initial.hits, MACRO_CALLS as u64);
        assert!(untypified_expressions(&db, main).unwrap().is_empty());

        // Typing in a statement neither changes the structure nor expands the calls again
        let edits = [
            ("1 + 2", "1 + 23"),
            ("1 + 23", "1 + 234"),
            ("1 + 234", "1 + 2"),
        ];
        let mut timings: Vec<Duration> = edits
            .repeat(3)
            .into_iter()
            .map(|(from, to)| {
                let start = Instant::now();
                assert!(!replace(&db, main, from, to));
                infer_function(&db, main, "many_macros");
                start.elapsed()
            })
            .collect();
        assert_eq!(expansion_stats(&db).misses, initial.misses);
        assert!(untypified_expressions(&db, main).unwrap().is_empty());
        timings.sort();
        let median = timings[timings.len() / 2];
        let budget = if cfg!(debug_assertions) {
            Duration::from_secs(2)
        } else {
            Duration::from_millis(20)
        };
        assert!(
            median < budget,
            "typing took {median:?} in a function with {MACRO_CALLS} macro calls"
        );

        // Editing a macro call expands that call only
        assert!(!replace(&db, main, "add!(1, total)", "add!(1000, total)"));
        infer_function(&db, main, "many_macros");
        assert_eq!(expansion_stats(&db).misses, initial.misses + 1);
        assert!(untypified_expressions(&db, main).unwrap().is_empty());
    });
}

/// The field `name` of `l.name` resolves to, which must exist in the current version of the
/// file.
fn resolve_field(db: &RoverDb, file: FileId, name: &str) -> Option<String> {
    let offset = offset_of(db, file, &format!("l.{name}")) + TextSize::new(2);
    let element = innermost_at(db, file, offset, |it| it.is_reference_element())
        .unwrap()
        .expect("a reference element");
    let target = element.reference(db).and_then(|it| it.resolve(db))?;
    let syntax = target
        .psi()
        .try_syntax(db)
        .unwrap_or_else(|| panic!("`l.{name}` resolves to the stale {target:?}"));
    Some(syntax.text().to_string())
}

#[test]
fn edits_of_local_items_do_not_change_the_rust_structure() {
    RsTestBase::new().run_with_hooks(engine(), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(
            "
            //- main.rs
            fn outer() -> u32 {
                struct Local { a: u32 }
                fn helper(l: Local) -> u32 { l.a }
                let value = 1;
                helper(Local { a: value })
            }
            fn other(l: Other) -> u32 { l.a }
            struct Other { a: u32 }
            ",
        ));
        let db = fixture.db().clone();
        let main = fixture.find_file_in_temp_dir("main.rs").unwrap();
        assert_eq!(resolve_field(&db, main, "a").as_deref(), Some("a: u32"));
        infer_function(&db, main, "outer");
        infer_function(&db, main, "other");

        assert!(!replace(&db, main, "let value = 1;", "let value = 10;"));
        assert!(!replace(
            &db,
            main,
            "struct Local { a: u32 }",
            "struct Local { a: u8 }"
        ));
        assert_eq!(resolve_field(&db, main, "a").as_deref(), Some("a: u8"));

        assert!(!replace(&db, main, "{ a: u8 }", "{ b: u8 }"));
        assert_eq!(resolve_field(&db, main, "a"), None);
        assert!(!replace(&db, main, "l.a }\n    let", "l.b }\n    let"));
        assert_eq!(resolve_field(&db, main, "b").as_deref(), Some("b: u8"));
        assert!(!replace(
            &db,
            main,
            "fn helper(l: Local)",
            "fn helper(l: &Local)"
        ));
        assert!(!replace(
            &db,
            main,
            "    let value",
            "    fn added() -> u32 { 2 }\n    let value"
        ));
        assert!(untypified_expressions(&db, main).unwrap().is_empty());

        assert!(replace(
            &db,
            main,
            "struct Other { a: u32 }",
            "struct Other { a: u16 }"
        ));
        assert!(replace(
            &db,
            main,
            "    let value",
            "    impl Other {}\n    let value"
        ));
    });
}

/// Colors every identifier and counts the elements it annotates.
struct CountingAnnotator(AtomicUsize);

impl Annotator for CountingAnnotator {
    fn annotate(&self, _db: &RoverDb, element: &SyntaxElement, holder: &mut AnnotationHolder) {
        self.0.fetch_add(1, Ordering::Relaxed);
        if element.kind() == SyntaxKind::IDENTIFIER.raw() {
            holder
                .new_silent_annotation(HighlightSeverity::Information)
                .text_attributes(RsColor::Keyword)
                .create();
        }
    }
}

/// All the annotators, enabled in the tests of `db`.
fn all_annotators(db: &RoverDb) -> Vec<(&'static str, &'static dyn Annotator)> {
    let enabled = EnabledAnnotators::get(db);
    for (name, _) in ALL_ANNOTATORS {
        enabled.enable(name);
    }
    ALL_ANNOTATORS.to_vec()
}

/// The colors of the annotators run one after another over the whole tree.
fn colors_of_whole_tree(
    db: &RoverDb,
    file: FileId,
    annotators: &[(&str, &dyn Annotator)],
) -> Vec<(TextRange, RsColor)> {
    let root = db.rust_syntax(file).unwrap();
    let mut colors = Vec::new();
    for (_, annotator) in annotators {
        let mut holder = AnnotationHolder::new(AnnotationSession::new(file));
        annotate_tree(db, &root, &[*annotator], &mut holder);
        colors.extend(
            holder
                .into_annotations()
                .into_iter()
                .filter_map(|it| Some((it.range, it.text_attributes?))),
        );
    }
    colors
}

#[test]
fn highlighting_is_recomputed_for_changed_items_only() {
    RsTestBase::new().run_with_hooks(engine(), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(
            "
            //- main.rs
            //! Docs
            struct S { field: u32 }
            fn edited(s: &mut S) -> u32 {
                let value = s.field + 1;
                value
            }
            fn untouched(s: S) -> u32 { s.field }
            ",
        ));
        let db = fixture.db().clone();
        let main = fixture.find_file_in_temp_dir("main.rs").unwrap();
        let counting = CountingAnnotator(AtomicUsize::new(0));
        let annotators: [(&str, &dyn Annotator); 1] = [("CountingAnnotator", &counting)];
        let colors = || {
            let root = db.rust_syntax(main).unwrap();
            annotator_colors(&db, main, &root, &annotators)
        };
        let annotated = || counting.0.swap(0, Ordering::Relaxed);
        let untouched_elements = || {
            let root = db.rust_syntax(main).unwrap();
            let untouched = root.children().last().unwrap();
            untouched.descendants_with_tokens().count()
        };

        let first = colors();
        let all_elements = annotated();
        assert_eq!(first, colors_of_whole_tree(&db, main, &annotators));
        assert_eq!(all_elements, annotated());
        colors();
        assert!(annotated() < all_elements / 10);

        assert!(!replace(&db, main, "s.field + 1", "s.field + 10"));
        let recolored = colors();
        let recolored_elements = annotated();
        assert_eq!(recolored, colors_of_whole_tree(&db, main, &annotators));
        annotated();
        assert!(recolored_elements <= all_elements - untouched_elements());

        let all = all_annotators(&db);
        let root = db.rust_syntax(main).unwrap();
        let colors = annotator_colors(&db, main, &root, &all);
        assert!(!colors.is_empty());
        assert_eq!(colors, colors_of_whole_tree(&db, main, &all));
        assert!(!replace(&db, main, "let value", "let mut value"));
        let root = db.rust_syntax(main).unwrap();
        assert_eq!(
            annotator_colors(&db, main, &root, &all),
            colors_of_whole_tree(&db, main, &all)
        );
    });
}

#[test]
fn highlighting_of_items_covers_injected_doctests() {
    RsTestBase::new().run_with_hooks(engine(), |fixture| {
        fixture.create_file_tree(&file_tree_from_text(
            "
            //- lib.rs
            /// ```
            /// let mut doc = 1u8;
            /// doc += 1;
            /// #[derive(Debug)]
            /// struct D<T>(T);
            /// unsafe fn danger() {}
            /// unsafe { danger() };
            /// let _ = D(doc).0;
            /// ```
            pub fn documented() -> u32 {
                let value = 1;
                value
            }
            ",
        ));
        let db = fixture.db().clone();
        let lib = fixture.find_file_in_temp_dir("lib.rs").unwrap();
        let all = all_annotators(&db);
        let doc_range = || {
            TextRange::at(
                offset_of(&db, lib, "let mut doc"),
                TextSize::of("let mut doc = 1u8;"),
            )
        };
        let colors = || {
            let root = db.rust_syntax(lib).unwrap();
            annotator_colors(&db, lib, &root, &all)
        };

        let first = colors();
        assert!(
            first
                .iter()
                .any(|(range, _)| doc_range().contains_range(*range)),
            "no colors in the doctest: {first:?}"
        );
        assert_eq!(first, colors_of_whole_tree(&db, lib, &all));
        assert_eq!(colors(), first);

        assert!(!replace(&db, lib, "let value = 1;", "let value = 10;"));
        let recolored = colors();
        assert!(
            recolored
                .iter()
                .any(|(range, _)| doc_range().contains_range(*range))
        );
        assert_eq!(recolored, colors_of_whole_tree(&db, lib, &all));
    });
}
