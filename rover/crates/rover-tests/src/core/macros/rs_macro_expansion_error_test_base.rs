//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsMacroExpansionErrorTestBase.kt

use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsPossibleMacroCall, RsPossibleMacroCallExt};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use crate::engine::resolve::element_at_marker;

const CLASS: &str = "RsMacroExpansionErrorTestBase";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkError", check_error);
    runner.register(CLASS, "checkErrorByTree", check_error);
}

/// `checkError<T>(code)`. The reified `checkErrorByTree<T>(code)` delegates to
/// `checkError(code, T::class.java)` as well, so its code is inlined as a single file.
fn check_error(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let error_class = ctx
        .call
        .type_args
        .first()
        .map(|it| it.rsplit('.').next().unwrap_or(it))
        .ok_or_else(|| Unsupported::new(format!("`{}` without an error class", ctx.call.callee)))?;
    ctx.base().run(|fixture| {
        fixture.inline_main(code);
        do_check(fixture, error_class);
    });
    Ok(())
}

#[track_caller]
fn do_check(fixture: &TestFixture, error_class: &str) {
    let db = fixture.db();
    let markers = fixture.find_markers("^");
    let (call, expected_error_message) = if markers.is_empty() {
        let root = db
            .rust_syntax(fixture.file_id())
            .expect("the opened file is a Rust file");
        let calls: Vec<AnyRsPossibleMacroCall> = root
            .descendants()
            .skip(1)
            .filter_map(|node| {
                AnyRsPossibleMacroCall::from_psi_node(PsiNode::new(RsNode::from(node)))
            })
            .filter(|it| it.is_macro_call(db))
            .collect();
        let [call] = <[_; 1]>::try_from(calls)
            .unwrap_or_else(|calls| panic!("Expected a single macro call, found {}", calls.len()));
        (call, None)
    } else {
        assert!(
            markers.len() == 1,
            "Expected a single `//^` marker, found {}",
            markers.len()
        );
        let marker = &markers[0];
        let element = expect_hook(element_at_marker(
            db,
            fixture.file_id(),
            marker.offset,
            fixture.config().follow_macro_expansions,
            |it| AnyRsPossibleMacroCall::from_psi_node(it.clone()).is_some(),
        ))
        .and_then(AnyRsPossibleMacroCall::from_psi_node)
        .unwrap_or_else(|| panic!("No RsPossibleMacroCall at the `//^` marker"));
        assert!(
            element.is_macro_call(db),
            "The element at the marker is not a macro call"
        );
        (element, Some(marker.data.clone()))
    };

    let err = match call.expansion_result(db) {
        Err(err) => err,
        Ok(_) => panic!("Expected a macro expansion error, got a successfully expanded macro"),
    };

    assert!(
        err.to_string().rsplit('.').next() == Some(error_class),
        "Expected error GetMacroExpansionError.{error_class}, got {err:?}"
    );

    if let Some(expected_error_message) = expected_error_message {
        assert_eq!(expected_error_message, err.to_user_viewable_message());
    }
}
