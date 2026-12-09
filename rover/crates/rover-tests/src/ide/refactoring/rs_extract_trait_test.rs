//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitBaseTest.kt

use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_ide::framework::find_element_at;
use rover_ide::refactoring::extract_trait::RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::{check_by_text, perform_editor_action};
use rover_test_harness::hooks::HookError;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

const ACTION_ID: &str = "Rust.RsExtractTrait";

/// `doTest(before, after)`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = ctx.call.string(0)?;
    let after = ctx.call.string(1)?;
    check(ctx, before, after)
}

/// `doUnavailableTest(before)`: the text is unchanged by the action.
fn do_unavailable_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let before = ctx.call.string(0)?;
    check(ctx, before, before)
}

fn check(ctx: &DriverContext<'_>, before: &str, after: &str) -> Result<(), Unsupported> {
    assert!(before.contains("/*caret*/"), "`before` must have a caret");
    ctx.base().run(|fixture| {
        check_by_text(
            fixture,
            &trim_indent(before),
            &trim_indent(after),
            "main.rs",
            |fixture| {
                mark_items_under_carets(fixture);
                perform_editor_action(fixture, ACTION_ID);
            },
        );
    });
    Ok(())
}

/// `markItemsUnderCarets`: marks the items at all carets as the members to extract.
///
/// The extract trait handler takes the item at the caret and the members intersecting the
/// selection, so the carets become a selection from the first caret to the last one, with the
/// caret at the end. Carets skipping a member in between cannot be expressed this way.
fn mark_items_under_carets(fixture: &mut TestFixture) {
    let carets = fixture.all_caret_offsets();
    let (Some(&first), Some(&last)) = (carets.first(), carets.last()) else {
        panic!("no caret in the editor");
    };
    fixture.with_editor(|db, editor| {
        let file = RsFileBase::from_file_id(db, editor.file_id()).expect("not a Rust file");
        let root = file.syntax(db);
        let items: Vec<AnyRsItemElement> = carets
            .iter()
            .map(|&offset| {
                find_element_at(&root, offset)
                    .and_then(|token| token.parent())
                    .and_then(|parent| {
                        PsiNode::new(RsNode::from(parent)).ancestor_or_self::<AnyRsItemElement>(db)
                    })
                    .expect("no item at the caret")
            })
            .collect();
        let span = TextRange::new(first, last);
        let skips_member = items
            .iter()
            .filter_map(|item| item.syntax(db).parent())
            .flat_map(|members| members.children())
            .filter(|node| {
                node.text_range()
                    .intersect(span)
                    .is_some_and(|range| !range.is_empty())
            })
            .filter_map(|node| AnyRsItemElement::from_psi_node(PsiNode::new(RsNode::from(node))))
            .any(|member| !items.contains(&member));
        if skips_member {
            std::panic::panic_any(HookError::Unsupported(
                "the carets of `markItemsUnderCarets` skip a member".to_owned(),
            ));
        }
        if first != last {
            editor.set_selection(first, last);
        }
        editor.move_caret_to_offset(last);
        root.tree_root()
            .user_data()
            .put(&RS_EXTRACT_TRAIT_MEMBER_IS_SELECTED, true);
    });
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsExtractTraitBaseTest", "doTest", do_test);
    runner.register(
        "RsExtractTraitBaseTest",
        "doUnavailableTest",
        do_unavailable_test,
    );
}
