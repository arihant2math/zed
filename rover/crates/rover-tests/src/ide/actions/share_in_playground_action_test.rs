//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/actions/ShareInPlaygroundActionTest.kt

use rover_base::bundle::RsBundle;
use rover_base::notifications::RecordingNotificationSink;
use rover_ide::actions::share_in_playground_action::{
    ShareInPlaygroundAction, ShareInPlaygroundUi, with_mock_playground_host,
};
use rover_test_harness::file_tree::file_tree;
use std::sync::Arc;

use parking_lot::Mutex;
use rover_ide::actions::share_in_playground_action::PlaygroundCode;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::mock_server::{MockResponse, MockServerFixture, RecordedRequest};
use rover_test_harness::regex::Regex;
use rover_test_harness::toolchain::RsWithToolchainTestBase;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::trim_indent;

use crate::runconfig::register_toolchain_tests;

pub fn register(runner: &mut CorpusRunner) {
    runner.register("ShareInPlaygroundActionTest", "doTest", do_test_driver);
    register_toolchain_tests(
        runner,
        "ShareInPlaygroundActionTest",
        &[
            ("test failed request", test_failed_request),
            (
                "test do not perform network request without user confirmation",
                test_do_not_perform_network_request_without_user_confirmation,
            ),
        ],
    );
}

/// `TestDialog.OK` or `TestDialog.NO` answering the confirmation.
struct TestDialog {
    ok: bool,
}

impl ShareInPlaygroundUi for TestDialog {
    fn confirm_share(&mut self, _title: &str, _message: &str) -> bool {
        self.ok
    }
}

/// `configure(code, edition)`.
fn configure(f: &mut ToolchainFixture, code: &str, edition: &str) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            &format!(
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
                edition = "{edition}"
            "#
            ),
        );
        b.dir("src", |b| {
            b.rust("main.rs", code);
        });
    });
    let project = f.create(&tree);
    f.open_file_in_editor(project.file_with_caret_or_selection());
}

/// `launchAction(edition, code, testDialog, handler)`: the content of the last notification.
fn launch_action(
    f: &mut ToolchainFixture,
    edition: &str,
    code: &str,
    ok: bool,
    handler: impl FnMut(&RecordedRequest) -> Option<MockResponse> + Send + 'static,
) -> Option<String> {
    configure(f, code, edition);
    launch_on_mock_server(handler, || action_launcher(f, ok))
}

/// `actionLauncher()` answering the confirmation with `ok`: the content of the last
/// notification.
fn action_launcher(f: &mut ToolchainFixture, ok: bool) -> Option<String> {
    let notifications = RecordingNotificationSink::default();
    let editor = f.fixture().editor();
    if ShareInPlaygroundAction.update(f.db(), editor) {
        ShareInPlaygroundAction.action_performed(
            f.db(),
            editor,
            &mut TestDialog { ok },
            &notifications,
        );
    }
    notifications.take().pop().map(|it| it.content)
}

/// The companion `launchAction(project, mockServerFixture, testDialog, actionLauncher, handler)`:
/// runs `action_launcher`, which answers the confirmation and returns the content of the
/// notification it shows, with the playground on a mock server answering with `handler`.
pub(crate) fn launch_on_mock_server(
    handler: impl FnMut(&RecordedRequest) -> Option<MockResponse> + Send + 'static,
    action_launcher: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let server = MockServerFixture::new();
    server.with_handler(handler);
    let mut notification_content = None;
    with_mock_playground_host(server.base_url(), || {
        notification_content = action_launcher();
    });
    server.check_no_failures();
    notification_content
}

const MOCK_GIST_ID: &str = "1234567890";

/// The companion `doTest(project, mockServerFixture, codeToShare, expectedEdition,
/// expectedChannel, actionLauncher)`: `action_launcher` shares `code_to_share` and shows a
/// notification linking to the playground of `expected_channel` and `expected_edition`.
pub(crate) fn do_test(
    code_to_share: &str,
    expected_edition: &str,
    expected_channel: &str,
    action_launcher: impl FnOnce() -> Option<String>,
) {
    let request_code = Arc::new(Mutex::new(None));
    let recorded = request_code.clone();
    let notification_content = launch_on_mock_server(
        move |request| {
            let code = serde_json::from_str::<PlaygroundCode>(&request.body)
                .expect("the request is a `PlaygroundCode`")
                .code;
            let response = serde_json::json!({
                "id": MOCK_GIST_ID,
                "url": format!("https://gist.github.com/{MOCK_GIST_ID}"),
                "code": code,
            });
            *recorded.lock() = Some(code);
            Some(
                MockResponse::default()
                    .with_body(response.to_string())
                    .with_header("Content-Type", "application/json"),
            )
        },
        action_launcher,
    )
    .expect("Notification is not shown");
    assert_eq!(
        Some(trim_indent(code_to_share)),
        request_code.lock().clone()
    );
    let url = Regex::new(r#"href="(.*)""#)
        .expect("a valid regex")
        .captures(&notification_content)
        .map(|it| it[1].to_owned())
        .expect("Notification content doesn't contain hyperlink");
    assert_eq!(
        format!(
            "https://play.rust-lang.org/?version={expected_channel}&edition={expected_edition}&gist={MOCK_GIST_ID}"
        ),
        url
    );
}

/// `doTest(edition, code, codeToShare)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let edition = match call.positional().first().and_then(|it| it.symbol_name()) {
        Some("EDITION_2015") => "2015",
        Some("EDITION_2018") => "2018",
        Some("EDITION_2021") => "2021",
        other => return Err(Unsupported::new(format!("unknown edition {other:?}"))),
    };
    let code = call.string(1)?;
    let code_to_share = call.string(2)?;
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        configure(f, code, edition);
        let channel = f
            .toolchain()
            .rustc_info
            .as_ref()
            .and_then(|it| it.version.as_ref())
            .and_then(|it| it.channel.channel())
            .expect("Can't get toolchain channel")
            .to_owned();
        do_test(code_to_share, edition, &channel, || {
            action_launcher(f, true)
        });
    });
    Ok(())
}

const CODE: &str = r#"
    fn main() {
        println!("Hello!");/*caret*/
    }
"#;

fn test_failed_request(f: &mut ToolchainFixture) {
    let notification_content = launch_action(f, "2018", CODE, true, |_| {
        Some(MockResponse::default().with_response_code(404))
    });
    assert_eq!(
        notification_content,
        Some(RsBundle::message(
            "action.Rust.ShareInPlayground.notification.error",
            &[]
        ))
    );
}

fn test_do_not_perform_network_request_without_user_confirmation(f: &mut ToolchainFixture) {
    launch_action(f, "2018", CODE, false, |_| {
        panic!("Unexpected network request without user confirmation")
    });
}
