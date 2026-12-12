//! REPL console completion and folding test bases.

use rover_base::text::{TextRange, TextSize};

use crate::descriptors::ProjectDescriptor;
use crate::file_tree::file_tree_from_text;
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{CompletionOutcome, ConsoleFold, expect_hook};
use crate::markers::{has_caret_marker, replace_caret_marker};
use crate::util::trim_indent;

/// The name of the file of the console input, `RsConsoleView.VIRTUAL_FILE_NAME`.
pub const CONSOLE_FILE_NAME: &str = "IntellijRustRepl.rs";

test_base!(
    /// `RsConsoleCompletionTestBase` with `RsConsoleCompletionTestFixture`: completion in the
    /// input of the Rust console after the commands it executed.
    RsConsoleCompletionTestBase {}
);

impl Default for RsConsoleCompletionTestBase {
    fn default() -> Self {
        RsConsoleCompletionTestBase::new()
    }
}

impl RsConsoleCompletionTestBase {
    pub fn new() -> RsConsoleCompletionTestBase {
        RsConsoleCompletionTestBase {
            base: RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib),
        }
    }

    /// `RsConsoleCompletionTestFixture.prepare(Before(previousCommands, lastCommand))`: an
    /// empty crate root and the console input; returns the previous commands, trimmed.
    #[track_caller]
    fn prepare(
        fixture: &mut TestFixture,
        previous_commands: &[&str],
        last_command: &str,
    ) -> Vec<String> {
        fixture.inline_file("", "main.rs");
        let last_command = trim_indent(last_command);
        assert!(
            has_caret_marker(&last_command),
            "Please, add `/*caret*/` or `<caret>` marker to\n{last_command}"
        );
        fixture.inline_file(&last_command, CONSOLE_FILE_NAME);
        previous_commands.iter().map(|it| trim_indent(it)).collect()
    }

    #[track_caller]
    fn complete(
        fixture: &mut TestFixture,
        previous_commands: &[String],
        auto_insert: bool,
    ) -> CompletionOutcome {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.complete_in_console(db, editor, previous_commands, 1, auto_insert))
        })
    }

    /// `RsConsoleCompletionTestFixture.checkContainsCompletion(Before(previousCommands,
    /// lastCommand), variants)`.
    #[track_caller]
    fn check_contains_completion_in(
        fixture: &mut TestFixture,
        previous_commands: &[&str],
        last_command: &str,
        variants: &[&str],
    ) {
        let previous_commands = Self::prepare(fixture, previous_commands, last_command);
        let lookups = match Self::complete(fixture, &previous_commands, false) {
            CompletionOutcome::Lookup(variants) => variants
                .into_iter()
                .map(|it| it.lookup_string)
                .collect::<Vec<_>>(),
            CompletionOutcome::Inserted => {
                panic!("Expected completions that contain {variants:?}, but no completions found")
            }
        };
        for variant in variants {
            assert!(
                lookups.iter().any(|it| it == variant),
                "Expected completions that contain {variant}, but got {lookups:?}"
            );
        }
    }

    /// `checkContainsCompletion(*commands, variants)`: the last command is the console input,
    /// the others were executed before. With a single previous command, also completes in
    /// both commands typed as one input, as is and inside `if true { }` and `fn main() { }`.
    #[track_caller]
    pub fn check_contains_completion(&self, commands: &[&str], variants: &[&str]) {
        let (last_command, previous_commands) = commands
            .split_last()
            .expect("`checkContainsCompletion` needs at least one command");
        self.base.run(|fixture| {
            Self::check_contains_completion_in(fixture, previous_commands, last_command, variants);
            if let [previous_command] = previous_commands {
                let all_commands = format!("{previous_command}{last_command}");
                for input in [
                    all_commands.clone(),
                    format!("if true {{ {all_commands} }}"),
                    format!("fn main() {{ {all_commands} }}"),
                ] {
                    Self::check_contains_completion_in(fixture, &[""], &input, variants);
                }
            }
        });
    }

    /// `checkSingleCompletion(previousCommands, lastCommandBefore, lastCommandAfter)`, the
    /// fixture's `doSingleCompletion`.
    #[track_caller]
    pub fn check_single_completion(
        &self,
        previous_commands: &str,
        last_command_before: &str,
        last_command_after: &str,
    ) {
        assert!(
            has_caret_marker(last_command_after),
            "`after` must have a caret marker"
        );
        self.base.run(|fixture| {
            let previous_commands =
                Self::prepare(fixture, &[previous_commands], last_command_before);
            match Self::complete(fixture, &previous_commands, true) {
                CompletionOutcome::Inserted => {}
                CompletionOutcome::Lookup(variants) if variants.len() == 1 => {
                    let hooks = fixture.hooks().clone();
                    fixture.with_editor(|db, editor| {
                        expect_hook(hooks.select_completion_in_console(
                            db,
                            editor,
                            &previous_commands,
                            &variants[0].lookup_string,
                            '\n',
                        ))
                    });
                }
                CompletionOutcome::Lookup(variants) => panic!(
                    "Expected a single completion, but got {}\n{}",
                    variants.len(),
                    variants
                        .iter()
                        .map(|it| it.lookup_string.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            }
            fixture.check_result(&replace_caret_marker(&trim_indent(last_command_after)));
        });
    }
}

test_base!(
    /// `RsConsoleFoldingTestBase`: folding of backtraces printed to a Rust console.
    RsConsoleFoldingTestBase {}
);

impl Default for RsConsoleFoldingTestBase {
    fn default() -> Self {
        RsConsoleFoldingTestBase::new()
    }
}

impl RsConsoleFoldingTestBase {
    pub fn new() -> RsConsoleFoldingTestBase {
        RsConsoleFoldingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doFoldingTest(tree, text)`: creates `tree`, prints `text` without its
    /// `//foldstart <placeholder>` and `//foldend` lines to the console and checks that the
    /// console folds exactly the lines between them.
    #[track_caller]
    pub fn do_folding_test(&self, tree: &str, text: &str) {
        let tree = file_tree_from_text(tree);
        let (input, expected_folds) = Self::create_console_fold_input(text);
        self.run(|fixture| {
            fixture.create_file_tree(&tree);
            let actual_folds = expect_hook(fixture.hooks().console_folds(fixture.db(), &input));
            assert_eq!(
                Self::render_text_with_folds(&input, &expected_folds),
                Self::render_text_with_folds(&input, &actual_folds),
            );
        });
    }

    fn render_text_with_folds(text: &str, folds: &[ConsoleFold]) -> String {
        let mut result = String::new();
        let mut offset = 0;
        for fold in folds {
            result.push_str(&text[offset..usize::from(fold.range.start())]);
            result.push_str(&fold.placeholder);
            offset = usize::from(fold.range.end());
        }
        result.push_str(&text[offset..]);
        result
    }

    fn create_console_fold_input(text: &str) -> (String, Vec<ConsoleFold>) {
        let mut expected_folds = Vec::new();
        let mut input = String::new();
        let mut current: Option<(String, TextSize)> = None;
        for line in trim_indent(text).split('\n') {
            if line.starts_with("//foldstart") {
                let placeholder = line.strip_prefix("//foldstart ").unwrap_or(line).trim();
                current = Some((placeholder.to_owned(), TextSize::of(input.as_str())));
            } else if line.starts_with("//foldend") {
                let (placeholder, start) = current
                    .take()
                    .expect("`//foldend` without a preceding `//foldstart`");
                let end = TextSize::of(input.as_str()) - TextSize::from(1);
                expected_folds.push(ConsoleFold {
                    placeholder,
                    range: TextRange::new(start, end),
                });
            } else {
                input.push_str(line);
                input.push('\n');
            }
        }
        assert!(
            current.is_none(),
            "`//foldstart` without a matching `//foldend`"
        );
        (input, expected_folds)
    }
}
