//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/refactoring/RsInlineFunctionRandomRefactoringTest.kt

use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use rover_base::cancel::CancellationToken;
use rover_cargo::project::settings::RsExternalLinterProjectSettingsService;
use rover_cargo::toolchain::tools::CargoCheckArgs;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsElementExt, RsFunctionExt, RsQualifiedNamedElementExt,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_ide::annotator::RsExternalLinterUtils;
use rover_ide::framework::{Editor, MockRefactoringUi, RefactoringContext};
use rover_ide::refactoring::inline_function::RsInlineFunctionProcessor;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::hooks::{MacroExpansionScope, expect_hook};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{
    RealProjectInfo, RsRealProjectTestBase, find_descendant_rust_files, open_real_project,
};
use rover_test_harness::toolchain::toolchain;

use crate::performance_tests::logical_position;

const ONLY_SAME_MOD: bool = true;
const ONLY_FUNCTIONS: bool = false;

pub fn register(runner: &mut CorpusRunner) {
    runner.register_skip_reason("RsInlineFunctionRandomRefactoringTest", |_| {
        Some(
            "random refactorings on a real project that repeat until one fails; upstream test \
             runs exclude it"
                .to_owned(),
        )
    });
    crate::performance_tests::register_project_tests(
        runner,
        "RsInlineFunctionRandomRefactoringTest",
        &[
            // when testing on cargo, remove `#![cfg_attr(test, deny(warnings))]` in
            // `src/cargo/lib.rs`
            ("test Cargo", RealProjectInfo::cargo),
            ("test clap", RealProjectInfo::clap),
            ("test tokio", RealProjectInfo::tokio),
        ],
        do_test,
    );
}

fn do_test(base: &RsTestBase, info: RealProjectInfo) {
    let base = RsRealProjectTestBase::new(base.clone());
    let name = base.name().to_owned();
    base.run(|f| {
        expect_hook(
            f.hooks()
                .set_macro_expansion_scope(f.db(), MacroExpansionScope::All, &name),
        );
        let base = open_real_project(f, &info).unwrap_or_else(|| panic!("Can't open project"));
        let db = f.db().clone();

        let files = collect_files(&db, &base, &name);
        let (first_file, _) = files.first().expect("Collection is empty.");
        invoke_cargo_check(&db, first_file);

        let seed = random_seed();
        println!("seed: {seed}");
        let mut random = Random::new(seed);
        for index in 0..=i32::MAX as usize {
            let (file, functions) = &files[random.next_below(files.len())];
            let Some((function, usage)) =
                choose_random_function_and_usage(&db, functions, &mut random)
            else {
                continue;
            };
            invoke_refactoring(&db, function, usage, index);
            invoke_cargo_check(&db, file);
        }
    });
}

fn invoke_refactoring(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    usage: Box<dyn RsReference>,
    index: usize,
) {
    let call = usage.element();
    if !is_method_or_function_call(db, &call) {
        return;
    }

    let call_text = format_method_or_function_call(db, &call);
    let call_text = call_text.split('\n').next().unwrap_or_default();
    let file_id = call
        .psi()
        .file_id()
        .expect("invariant: a reference of a project file is in a file");
    let text = db.file_text(file_id).unwrap_or_default();
    let line = logical_position(&text, call.text_range().start()).0 + 1;
    let mod_name = call
        .containing_mod(db)
        .and_then(|it| AnyRsQualifiedNamedElement::from_psi_node(it.psi()))
        .and_then(|it| it.qualified_name(db))
        .unwrap_or_else(|| "null".to_owned());
    println!("#{index} Inlining `{call_text}` in {mod_name}  :{line}");
    let processor = RsInlineFunctionProcessor::new(function.clone(), Some(usage), true, false);
    let file =
        RsFileBase::from_file_id(db, file_id).expect("invariant: the call is in a Rust file");
    let mut editor = Editor::for_file(db, file_id).expect("invariant: the call is in a file");
    let mut ui = MockRefactoringUi::new();
    let mut ctx = RefactoringContext::new(db, &mut editor, file, &mut ui);
    processor
        .run(&mut ctx)
        .unwrap_or_else(|error| panic!("cannot inline the function: {error}"));
    ctx.commit()
        .unwrap_or_else(|error| panic!("cannot apply the refactoring: {error}"));
}

/// The Rust files of the project with the functions to inline in them.
fn collect_files(
    db: &RoverDb,
    base: &rover_base::vfs::VfsPath,
    name: &str,
) -> Vec<(RsFile, Vec<PsiNode<RsFunction>>)> {
    find_descendant_rust_files(db, base)
        .into_iter()
        .filter_map(|file| {
            let functions: Vec<PsiNode<RsFunction>> = file
                .psi_node()
                .syntax(db)
                .descendants()
                .filter_map(|node| {
                    PsiNode::<RsFunction>::from_psi_node(PsiNode::new(RsNode::from(node)))
                })
                .filter(|it| {
                    !ONLY_FUNCTIONS
                        || it.parent(db).is_some_and(|parent| {
                            matches!(parent.kind(), SyntaxKind::FILE | SyntaxKind::MOD_ITEM)
                        })
                })
                .filter(|it| !name.is_empty() || !it.is_method(db))
                .collect();
            if functions.is_empty() {
                return None;
            }
            Some((file, functions))
        })
        .collect()
}

fn choose_random_function_and_usage<'a>(
    db: &RoverDb,
    functions: &'a [PsiNode<RsFunction>],
    random: &mut Random,
) -> Option<(&'a PsiNode<RsFunction>, Box<dyn RsReference>)> {
    let function = &functions[random.next_below(functions.len())];
    if !can_be_inlined(db, function) {
        return None;
    }
    let function_mod = function.containing_mod(db);
    let mut usages: Vec<Box<dyn RsReference>> = function
        .search_references(db, None)
        .into_iter()
        .filter(|it| !ONLY_SAME_MOD || it.element().containing_mod(db) == function_mod)
        .collect();
    if usages.is_empty() {
        return None;
    }
    let usage = usages.swap_remove(random.next_below(usages.len()));
    Some((function, usage))
}

/// Runs `cargo check` for the target of `file`, failing on errors not caused by inlining
/// without adding imports or type annotations.
fn invoke_cargo_check(db: &RoverDb, file: &RsFile) {
    let Some(toolchain) = toolchain() else {
        return;
    };
    let workspace = file
        .cargo_workspace(db)
        .expect("invariant: the file belongs to a Cargo workspace");
    let target = file
        .containing_cargo_target(db)
        .expect("invariant: the file belongs to a Cargo target");
    let settings = db.service::<RsExternalLinterProjectSettingsService>();
    let args = CargoCheckArgs::for_target(
        &target,
        settings.tool(),
        &settings.additional_arguments(),
        settings.channel(),
        settings.envs(),
    );
    let result = RsExternalLinterUtils::check_lazily(
        db,
        toolchain,
        CancellationToken::never(),
        workspace.content_root(),
        args,
    );
    let result = LazyLock::force(&result)
        .as_ref()
        .expect("the external linter has no result");
    for message in &result.messages {
        match message.message.level.as_str() {
            "warning" | "failure-note" => continue,
            "error" => {
                let error_message = &message.message.message;
                if is_ignored_error(error_message) {
                    continue;
                }
                panic!("{error_message}");
            }
            level => panic!("unknown message type {level}: `{message:?}`"),
        }
    }
}

/// `IGNORED_ERRORS.any { it.containsMatchIn(errorMessage) }`.
fn is_ignored_error(message: &str) -> bool {
    // `Ok(...)?` etc
    message.contains("type annotations needed")
        || message.contains("cannot infer type")
        // "aborting due to .* previous errors"
        || message
            .find("aborting due to ")
            .is_some_and(|start| message[start + "aborting due to ".len()..].contains(" previous errors"))
        || message.contains("aborting due to previous error")
        // add needed imports: "use of undeclared .*", "cannot find .* `.*` in this scope"
        || message.contains("use of undeclared ")
        || is_cannot_find_in_this_scope(message)
        || message.contains("an inner attribute is not permitted in this context")
}

/// Whether `message` matches `cannot find .* `.*` in this scope`.
fn is_cannot_find_in_this_scope(message: &str) -> bool {
    message
        .match_indices("cannot find ")
        .any(|(start, prefix)| {
            let rest = &message[start + prefix.len()..];
            rest.match_indices(" `").any(|(tick, _)| {
                rest[tick + 2..]
                    .match_indices("` in this scope")
                    .next()
                    .is_some()
            })
        })
}

fn can_be_inlined(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    !RsInlineFunctionProcessor::does_function_have_multiple_returns(db, function)
        && !RsInlineFunctionProcessor::is_function_recursive(db, function)
}

fn is_method_or_function_call(db: &RoverDb, element: &AnyRsElement) -> bool {
    let psi = element.psi();
    match psi.kind() {
        SyntaxKind::METHOD_CALL => true,
        SyntaxKind::PATH => psi.parent(db).is_some_and(|parent| {
            parent.kind() == SyntaxKind::PATH_EXPR
                && parent
                    .parent(db)
                    .is_some_and(|it| it.kind() == SyntaxKind::CALL_EXPR)
        }),
        _ => false,
    }
}

fn format_method_or_function_call(db: &RoverDb, element: &AnyRsElement) -> String {
    let psi = element.psi();
    let parent = psi.parent(db);
    let node: Option<PsiNode<RsNode>> = if psi.kind() == SyntaxKind::METHOD_CALL {
        parent
    } else {
        parent.and_then(|it| it.parent(db))
    };
    node.map(|it| it.text(db)).unwrap_or_default()
}

fn random_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |it| it.as_nanos() as u64)
}

/// A SplitMix64 generator, `kotlin.random.Random(seed)`.
struct Random {
    state: u64,
}

impl Random {
    fn new(seed: u64) -> Random {
        Random { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A random index below `bound`.
    fn next_below(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "Collection is empty.");
        (self.next_u64() % bound as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_errors() {
        assert!(is_ignored_error("type annotations needed for `Vec<T>`"));
        assert!(is_ignored_error("aborting due to 2 previous errors"));
        assert!(is_ignored_error("cannot find type `Foo` in this scope"));
        assert!(is_ignored_error("use of undeclared crate or module `foo`"));
        assert!(!is_ignored_error("mismatched types"));
        assert!(!is_ignored_error("cannot find type Foo in this scope"));
    }

    #[test]
    fn random_indices_are_in_bounds() {
        let mut random = Random::new(42);
        assert!((0..100).all(|_| random.next_below(7) < 7));
    }
}
