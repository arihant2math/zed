//! User-facing notifications and diagnostic severities, replacing IntelliJ's notification
//! balloons, `HighlightSeverity` and `ProblemHighlightType`.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// The type of a notification, mirroring IntelliJ's `NotificationType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotificationSeverity {
    Information,
    Warning,
    Error,
}

/// An action offered by a notification. Clients report the chosen `id` back to the server.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NotificationAction {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Notification {
    pub title: String,
    pub content: String,
    pub severity: NotificationSeverity,
    pub actions: Vec<NotificationAction>,
}

impl Notification {
    pub fn new(
        title: impl Into<String>,
        content: impl Into<String>,
        severity: NotificationSeverity,
    ) -> Notification {
        Notification {
            title: title.into(),
            content: content.into(),
            severity,
            actions: Vec::new(),
        }
    }

    pub fn with_action(mut self, id: impl Into<String>, title: impl Into<String>) -> Notification {
        self.actions.push(NotificationAction {
            id: id.into(),
            title: title.into(),
        });
        self
    }
}

/// Where notifications are shown, e.g. LSP `window/showMessage`.
pub trait NotificationSink: Send + Sync {
    fn notify(&self, notification: Notification);
}

/// Logs notifications, for contexts without a client to show them.
#[derive(Debug, Default)]
pub struct LoggingNotificationSink;

impl NotificationSink for LoggingNotificationSink {
    fn notify(&self, notification: Notification) {
        let Notification {
            title,
            content,
            severity,
            ..
        } = notification;
        match severity {
            NotificationSeverity::Information => tracing::info!("{title}: {content}"),
            NotificationSeverity::Warning => tracing::warn!("{title}: {content}"),
            NotificationSeverity::Error => tracing::error!("{title}: {content}"),
        }
    }
}

/// Collects notifications for inspection in tests.
#[derive(Debug, Default)]
pub struct RecordingNotificationSink {
    notifications: Mutex<Vec<Notification>>,
}

impl RecordingNotificationSink {
    pub fn take(&self) -> Vec<Notification> {
        std::mem::take(&mut self.notifications.lock())
    }
}

impl NotificationSink for RecordingNotificationSink {
    fn notify(&self, notification: Notification) {
        self.notifications.lock().push(notification);
    }
}

/// The severity of a highlighted problem, ordered from least to most severe like IntelliJ's
/// `HighlightSeverity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    Information,
    TextAttributes,
    GenericServerErrorOrWarning,
    WeakWarning,
    Warning,
    Error,
}

impl Severity {
    pub const fn name(self) -> &'static str {
        match self {
            Severity::Information => "INFORMATION",
            Severity::TextAttributes => "TEXT ATTRIBUTES",
            Severity::GenericServerErrorOrWarning => "SERVER PROBLEM",
            Severity::WeakWarning => "WEAK WARNING",
            Severity::Warning => "WARNING",
            Severity::Error => "ERROR",
        }
    }

    pub const fn value(self) -> u32 {
        match self {
            Severity::Information => 10,
            Severity::TextAttributes => 11,
            Severity::GenericServerErrorOrWarning => 100,
            Severity::WeakWarning => 200,
            Severity::Warning => 300,
            Severity::Error => 400,
        }
    }
}

/// How a problem is highlighted, mirroring IntelliJ's `ProblemHighlightType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HighlightKind {
    /// Highlighted according to the severity configured for the inspection.
    GenericErrorOrWarning,
    LikeUnknownSymbol,
    LikeDeprecated,
    LikeUnusedSymbol,
    Error,
    Warning,
    GenericError,
    WeakWarning,
    /// Not highlighted, only offers quick fixes.
    Information,
    LikeMarkedForRemoval,
    /// Places that were not checked by local analysis.
    PossibleProblem,
}

impl HighlightKind {
    /// The severity this kind enforces regardless of the inspection settings.
    pub const fn forced_severity(self) -> Option<Severity> {
        match self {
            HighlightKind::Error | HighlightKind::GenericError => Some(Severity::Error),
            HighlightKind::Warning => Some(Severity::Warning),
            HighlightKind::WeakWarning => Some(Severity::WeakWarning),
            HighlightKind::Information => Some(Severity::Information),
            HighlightKind::GenericErrorOrWarning
            | HighlightKind::LikeUnknownSymbol
            | HighlightKind::LikeDeprecated
            | HighlightKind::LikeUnusedSymbol
            | HighlightKind::LikeMarkedForRemoval
            | HighlightKind::PossibleProblem => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severities_are_ordered() {
        assert!(Severity::Error > Severity::Warning);
        assert!(Severity::WeakWarning > Severity::Information);
        let mut severities = [
            Severity::Error,
            Severity::Information,
            Severity::WeakWarning,
        ];
        severities.sort();
        assert!(
            severities
                .windows(2)
                .all(|pair| pair[0].value() < pair[1].value())
        );
        assert_eq!(
            HighlightKind::GenericError.forced_severity(),
            Some(Severity::Error)
        );
        assert_eq!(HighlightKind::LikeUnusedSymbol.forced_severity(), None);
    }

    #[test]
    fn recording_sink() {
        let sink = RecordingNotificationSink::default();
        let sink_ref: &dyn NotificationSink = &sink;
        sink_ref.notify(
            Notification::new(
                "Cargo",
                "Project update failed",
                NotificationSeverity::Error,
            )
            .with_action("retry", "Retry"),
        );
        let notifications = sink.take();
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0].actions[0].id, "retry");
        assert!(sink.take().is_empty());
    }
}
