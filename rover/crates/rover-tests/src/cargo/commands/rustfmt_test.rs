//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/commands/RustfmtTest.kt

use rover_base::openapiext::TestmarkPred;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::settings::{RustfmtProjectSettings, RustfmtProjectSettingsService};
use rover_cargo::toolchain::RustChannel;
use rover_ide::formatter::util::RustfmtTestmarks;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext, Unsupported};
use rover_test_harness::kotlin_dsl::file_tree_from_kotlin;
use rover_test_harness::toolchain::{RsWithToolchainTestBase, ToolchainFixture};
use rover_test_harness::util::{expect_failure, trim_indent};

const CLASS: &str = "RustfmtTest";

type Action = fn(&mut ToolchainFixture);

pub fn register(runner: &mut CorpusRunner) {
    let tests: &[(&str, Action)] = &[
        (
            "test rustfmt is used for whole file formatting",
            reformat_whole_file,
        ),
        (
            "test rustfmt is not used for part of file formatting",
            reformat_before_main,
        ),
        ("test rustfmt file action", reformat_file),
        ("test rustfmt file action ignores emit option 1", |f| {
            modify_settings(f, |it| it.additional_arguments = "--emit files".to_owned());
            reformat_file(f);
        }),
        ("test rustfmt file action ignores emit option 2", |f| {
            modify_settings(f, |it| it.additional_arguments = "--emit=files".to_owned());
            reformat_file(f);
        }),
        (
            "test rustfmt file action with edited configuration 1",
            |f| {
                modify_settings(f, |it| {
                    it.additional_arguments = "--unstable-features".to_owned();
                    it.channel = RustChannel::Nightly;
                });
                reformat_file(f);
            },
        ),
        (
            "test rustfmt file action with edited configuration 2",
            |f| {
                modify_settings(f, |it| {
                    it.additional_arguments = "--unstable-features".to_owned();
                    it.channel = RustChannel::Stable;
                });
                expect_failure(|| reformat_file(f));
            },
        ),
        (
            "test rustfmt file action supports toolchain override",
            |f| {
                modify_settings(f, |it| {
                    it.additional_arguments = "+nightly --unstable-features".to_owned();
                });
                reformat_file(f);
            },
        ),
        ("test rustfmt file action edition 2018", reformat_file),
        ("test rustfmt cargo project action", reformat_cargo_project),
        (
            "test rustfmt cargo project action with edited configuration 1",
            |f| {
                modify_settings(f, |it| {
                    it.additional_arguments = "--unstable-features".to_owned();
                    it.channel = RustChannel::Nightly;
                });
                reformat_cargo_project(f);
            },
        ),
        (
            "test rustfmt cargo project action with edited configuration 2",
            |f| {
                modify_settings(f, |it| {
                    it.additional_arguments = "--unstable-features".to_owned();
                    it.channel = RustChannel::Stable;
                });
                expect_failure(|| reformat_cargo_project(f));
            },
        ),
        ("test rustfmt on save", |f| {
            let fixture = f.fixture_mut();
            let hooks = fixture.hooks().clone();
            expect_hook(fixture.with_editor(|db, editor| hooks.type_text(db, editor, "\n\n\n")));
            modify_settings(f, |it| it.run_rustfmt_on_save = true);
            f.save_all_documents_with_editor();
        }),
        ("test use config from project root", reformat_whole_file),
        (
            "test use config from workspace root (rustfmt dot toml)",
            reformat_whole_file,
        ),
        (
            "test use config from workspace root (dot rustfmt dot toml)",
            reformat_whole_file,
        ),
        (
            "test use config from workspace root overrides config from project root",
            reformat_whole_file,
        ),
        (
            "test use config from project root if config from workspace root is not presented",
            reformat_whole_file,
        ),
    ];
    for &(name, action) in tests {
        runner.register_method(CLASS, name, move |ctx| do_test(ctx, action));
    }
}

/// `doTest(treeBuilder, expectedText, action)`: the tree and the expected text come from the
/// literal arguments of the call; without an expected text, the text before the action is
/// expected.
fn do_test(ctx: &MethodContext<'_>, action: Action) -> Result<(), Unsupported> {
    let [call] = ctx.method.calls.as_slice() else {
        return Err(Unsupported::new("expected a single `doTest` call"));
    };
    let tree = file_tree_from_kotlin(call.code(0)?)?;
    let expected = call.string(1).ok().map(trim_indent);
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        let project = f.create(&tree);
        f.fixture_mut()
            .configure_from_temp_project_file(project.file_with_caret());
        let expected = expected.clone().unwrap_or_else(|| f.fixture().file_text());
        action(f);
        assert_eq!(expected.trim(), f.fixture().editor().text().trim());
    });
    Ok(())
}

/// `project.rustfmtSettings.modifyTemporary(testRootDisposable) { ... }`.
fn modify_settings(f: &ToolchainFixture, modify: impl FnOnce(&mut RustfmtProjectSettings)) {
    let settings = f.db().service::<RustfmtProjectSettingsService>();
    let mut state = settings.state();
    modify(&mut state);
    settings.load_state(state);
}

/// `reformatRange(file, textRange, shouldHitTestmark)`.
fn reformat_range(f: &mut ToolchainFixture, range: Option<TextRange>, should_hit_testmark: bool) {
    modify_settings(f, |it| it.use_rustfmt = true);
    let reformat = |f: &mut ToolchainFixture| {
        let fixture = f.fixture_mut();
        let hooks = fixture.hooks().clone();
        expect_hook(fixture.with_editor(|db, editor| hooks.reformat(db, editor, range)));
    };
    if should_hit_testmark {
        RustfmtTestmarks::RUSTFMT_USED.check_hit(|| reformat(f));
    } else {
        RustfmtTestmarks::RUSTFMT_USED.check_not_hit(|| reformat(f));
    }
}

fn reformat_whole_file(f: &mut ToolchainFixture) {
    reformat_range(f, None, true);
}

fn reformat_before_main(f: &mut ToolchainFixture) {
    let text = f.fixture().file_text();
    let end_offset = text.find("fn main").expect("no `fn main`");
    let range = TextRange::new(
        TextSize::from(0),
        TextSize::try_from(end_offset).expect("a small file"),
    );
    reformat_range(f, Some(range), false);
}

fn perform_action(f: &mut ToolchainFixture, action_id: &str) {
    let fixture = f.fixture_mut();
    let hooks = fixture.hooks().clone();
    expect_hook(
        fixture.with_editor(|db, editor| hooks.perform_editor_action(db, editor, action_id)),
    );
}

/// `myFixture.launchAnAction("Cargo.RustfmtFile")`.
fn reformat_file(f: &mut ToolchainFixture) {
    perform_action(f, "Cargo.RustfmtFile");
}

/// `myFixture.launchAnAction("Cargo.RustfmtCargoProject")`.
fn reformat_cargo_project(f: &mut ToolchainFixture) {
    perform_action(f, "Cargo.RustfmtCargoProject");
}
