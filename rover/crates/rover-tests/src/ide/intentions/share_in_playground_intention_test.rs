//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/intentions/ShareInPlaygroundIntentionTest.kt

use std::fmt;
use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_cargo::project::model::impl_::default_edition_for_tests;
use rover_test_harness::harness::RsIntentionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;
use tracing::field::{Field, Visit};
use tracing::{Event, Metadata, Subscriber, span};

use crate::ide::actions::share_in_playground_action_test;

pub fn register(runner: &mut CorpusRunner) {
    runner.register("ShareInPlaygroundIntentionTest", "doTest", do_test_driver);
}

/// `doTest(code, codeToShare)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = trim_indent(ctx.call.string(0)?);
    let code_to_share = ctx.call.string(1)?;
    let base = RsIntentionTestBase::new("ShareInPlaygroundIntention")
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    base.run(|f| {
        f.inline_file(&code, "main.rs");
        share_in_playground_action_test::do_test(
            code_to_share,
            default_edition_for_tests().presentation(),
            "stable",
            || {
                let title =
                    RsBundle::message("action.Rust.ShareInPlayground.notification.title", &[]);
                let log = Arc::new(NotificationLog::default());
                tracing::subscriber::with_default(log.clone(), || base.launch(f));
                let messages = std::mem::take(&mut *log.messages.lock());
                messages
                    .iter()
                    .rev()
                    .find_map(|it| it.strip_prefix(&format!("{title}: ")))
                    .map(str::to_owned)
            },
        );
    });
    Ok(())
}

/// The target of the events `LoggingNotificationSink` shows notifications as, which is where
/// the intention reports the shared code.
const NOTIFICATIONS_TARGET: &str = "rover_base::notifications";

/// Records the notifications logged on the current thread, `title: content` each.
#[derive(Default)]
struct NotificationLog {
    messages: Mutex<Vec<String>>,
}

impl Subscriber for NotificationLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event() && metadata.target() == NOTIFICATIONS_TARGET
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _span: &span::Id, _values: &span::Record<'_>) {}

    fn record_follows_from(&self, _span: &span::Id, _follows: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = MessageVisitor(None);
        event.record(&mut message);
        if let Some(message) = message.0 {
            self.messages.lock().push(message);
        }
    }

    fn enter(&self, _span: &span::Id) {}

    fn exit(&self, _span: &span::Id) {}
}

struct MessageVisitor(Option<String>);

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = Some(format!("{value:?}"));
        }
    }
}
