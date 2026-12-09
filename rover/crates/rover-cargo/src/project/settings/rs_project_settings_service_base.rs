//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/settings/RsProjectSettingsServiceBase.kt

use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::RwLock;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The persistent state of a settings service.
///
/// Instead of annotating properties with `@AffectsCargoMetadata` and `@AffectsHighlighting`,
/// a state compares exactly the annotated properties in
/// [`RsProjectSettingsBase::affects_cargo_metadata`] and
/// [`RsProjectSettingsBase::affects_highlighting`].
pub trait RsProjectSettingsBase:
    fmt::Debug + Clone + PartialEq + Default + Serialize + DeserializeOwned + Send + Sync + 'static
{
    /// The name the state is persisted under.
    const STATE_NAME: &'static str;

    /// Whether a property affecting `cargo metadata` differs between `old` and `new`.
    fn affects_cargo_metadata(_old: &Self, _new: &Self) -> bool {
        false
    }

    /// Whether a property affecting highlighting differs between `old` and `new`.
    fn affects_highlighting(_old: &Self, _new: &Self) -> bool {
        false
    }

    /// Fixes up a state loaded from storage.
    fn after_load(&mut self) {}
}

/// A change of the state of a settings service.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsChangedEventBase<T> {
    pub old_state: T,
    pub new_state: T,
}

impl<T: RsProjectSettingsBase> SettingsChangedEventBase<T> {
    pub fn affects_cargo_metadata(&self) -> bool {
        T::affects_cargo_metadata(&self.old_state, &self.new_state)
    }

    pub fn affects_highlighting(&self) -> bool {
        T::affects_highlighting(&self.old_state, &self.new_state)
    }

    /// Use it like `event.is_changed(|it| &it.foo)` to check whether `foo` is changed or not.
    pub fn is_changed<V: PartialEq + ?Sized>(&self, prop: impl Fn(&T) -> &V) -> bool {
        prop(&self.old_state) != prop(&self.new_state)
    }
}

/// A [`SettingsChangedEventBase`] of any settings type, as seen by [`RsSettingsListener`]s.
/// Downcast it with [`DynSettingsChangedEvent::as_any`] to inspect concrete properties.
pub trait DynSettingsChangedEvent: fmt::Debug + Send + Sync {
    fn affects_cargo_metadata(&self) -> bool;

    fn affects_highlighting(&self) -> bool;

    fn as_any(&self) -> &dyn Any;
}

impl<T: RsProjectSettingsBase> DynSettingsChangedEvent for SettingsChangedEventBase<T> {
    fn affects_cargo_metadata(&self) -> bool {
        SettingsChangedEventBase::affects_cargo_metadata(self)
    }

    fn affects_highlighting(&self) -> bool {
        SettingsChangedEventBase::affects_highlighting(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl dyn DynSettingsChangedEvent + '_ {
    pub fn downcast_ref<T: RsProjectSettingsBase>(&self) -> Option<&SettingsChangedEventBase<T>> {
        self.as_any().downcast_ref()
    }
}

/// Listens to the changes of settings, the equivalent of the `RUST_SETTINGS_TOPIC` subscribers.
/// Listeners are expected to restart highlighting when
/// [`DynSettingsChangedEvent::affects_highlighting`] holds.
pub trait RsSettingsListener: Send + Sync {
    fn settings_changed(&self, event: &dyn DynSettingsChangedEvent);
}

impl<F: Fn(&dyn DynSettingsChangedEvent) + Send + Sync> RsSettingsListener for F {
    fn settings_changed(&self, event: &dyn DynSettingsChangedEvent) {
        self(event)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SettingsListenerId(u64);

/// A settings service holding a state of type `T` and notifying listeners about its changes.
pub struct RsProjectSettingsServiceBase<T> {
    state: RwLock<T>,
    listeners: RwLock<Vec<(SettingsListenerId, Arc<dyn RsSettingsListener>)>>,
    next_listener_id: AtomicU64,
}

impl<T: RsProjectSettingsBase> Default for RsProjectSettingsServiceBase<T> {
    fn default() -> Self {
        RsProjectSettingsServiceBase::new(T::default())
    }
}

impl<T: RsProjectSettingsBase> fmt::Debug for RsProjectSettingsServiceBase<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct(T::STATE_NAME)
            .field("state", &*self.state.read())
            .finish()
    }
}

impl<T: RsProjectSettingsBase> RsProjectSettingsServiceBase<T> {
    pub fn new(state: T) -> RsProjectSettingsServiceBase<T> {
        RsProjectSettingsServiceBase {
            state: RwLock::new(state),
            listeners: RwLock::new(Vec::new()),
            next_listener_id: AtomicU64::new(0),
        }
    }

    /// A snapshot of the current state.
    pub fn state(&self) -> T {
        self.state.read().clone()
    }

    pub fn with_state<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.state.read())
    }

    /// Replaces the state without notifying listeners, e.g. when reading it from storage.
    pub fn load_state(&self, mut state: T) {
        state.after_load();
        *self.state.write() = state;
    }

    pub fn modify(&self, action: impl FnOnce(&mut T)) {
        let event = {
            let mut state = self.state.write();
            let old_state = state.clone();
            action(&mut state);
            SettingsChangedEventBase {
                old_state,
                new_state: state.clone(),
            }
        };
        self.notify_settings_changed(&event);
    }

    /// Modifies the state until the returned guard is dropped. Listeners are not notified.
    pub fn modify_temporary(
        self: &Arc<Self>,
        action: impl FnOnce(&mut T),
    ) -> SettingsRestoreGuard<T> {
        let old_state = self.state();
        let mut new_state = old_state.clone();
        action(&mut new_state);
        self.load_state(new_state);
        SettingsRestoreGuard {
            service: self.clone(),
            old_state: Some(old_state),
        }
    }

    pub fn subscribe(&self, listener: Arc<dyn RsSettingsListener>) -> SettingsListenerId {
        let id = SettingsListenerId(self.next_listener_id.fetch_add(1, Ordering::Relaxed));
        self.listeners.write().push((id, listener));
        id
    }

    pub fn unsubscribe(&self, id: SettingsListenerId) {
        self.listeners.write().retain(|(it, _)| *it != id);
    }

    fn notify_settings_changed(&self, event: &SettingsChangedEventBase<T>) {
        let listeners: Vec<_> = self
            .listeners
            .read()
            .iter()
            .map(|(_, listener)| listener.clone())
            .collect();
        for listener in listeners {
            listener.settings_changed(event);
        }
    }
}

/// Restores the state replaced by [`RsProjectSettingsServiceBase::modify_temporary`] on drop.
#[must_use = "the settings are restored when the guard is dropped"]
pub struct SettingsRestoreGuard<T: RsProjectSettingsBase> {
    service: Arc<RsProjectSettingsServiceBase<T>>,
    old_state: Option<T>,
}

impl<T: RsProjectSettingsBase> Drop for SettingsRestoreGuard<T> {
    fn drop(&mut self) {
        if let Some(old_state) = self.old_state.take() {
            self.service.load_state(old_state);
        }
    }
}

/// Serializes [`crate::toolchain::RustChannel`] by its Kotlin enum constant name.
pub(crate) mod rust_channel_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::toolchain::RustChannel;

    pub(crate) fn name(channel: RustChannel) -> &'static str {
        match channel {
            RustChannel::Default => "DEFAULT",
            RustChannel::Stable => "STABLE",
            RustChannel::Beta => "BETA",
            RustChannel::Nightly => "NIGHTLY",
            RustChannel::Dev => "DEV",
        }
    }

    pub(crate) fn serialize<S: Serializer>(
        channel: &RustChannel,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(name(*channel))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<RustChannel, D::Error> {
        let value = String::deserialize(deserializer)?;
        Ok(RustChannel::ALL
            .into_iter()
            .find(|channel| name(*channel) == value)
            .unwrap_or_default())
    }
}

/// Serializes [`crate::toolchain::ExternalLinter`] by its Kotlin enum constant name.
pub(crate) mod external_linter_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::toolchain::ExternalLinter;

    const ALL: [ExternalLinter; 2] = [ExternalLinter::CargoCheck, ExternalLinter::Clippy];

    pub(crate) fn name(linter: ExternalLinter) -> &'static str {
        match linter {
            ExternalLinter::CargoCheck => "CARGO_CHECK",
            ExternalLinter::Clippy => "CLIPPY",
        }
    }

    pub(crate) fn serialize<S: Serializer>(
        linter: &ExternalLinter,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(name(*linter))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ExternalLinter, D::Error> {
        let value = String::deserialize(deserializer)?;
        Ok(ALL
            .into_iter()
            .find(|linter| name(*linter) == value)
            .unwrap_or(ExternalLinter::DEFAULT))
    }
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct TestSettings {
        metadata: String,
        highlighting: bool,
        other: u32,
    }

    impl Default for TestSettings {
        fn default() -> Self {
            TestSettings {
                metadata: String::new(),
                highlighting: true,
                other: 0,
            }
        }
    }

    impl RsProjectSettingsBase for TestSettings {
        const STATE_NAME: &'static str = "TestSettings";

        fn affects_cargo_metadata(old: &Self, new: &Self) -> bool {
            old.metadata != new.metadata
        }

        fn affects_highlighting(old: &Self, new: &Self) -> bool {
            old.highlighting != new.highlighting
        }

        fn after_load(&mut self) {
            self.other = self.other.min(10);
        }
    }

    #[test]
    fn modify_notifies_listeners() {
        let service = RsProjectSettingsServiceBase::<TestSettings>::default();
        let events: Arc<Mutex<Vec<(bool, bool, bool)>>> = Arc::default();
        let id = service.subscribe(Arc::new({
            let events = events.clone();
            move |event: &dyn DynSettingsChangedEvent| {
                let concrete = event.downcast_ref::<TestSettings>().unwrap();
                events.lock().push((
                    event.affects_cargo_metadata(),
                    event.affects_highlighting(),
                    concrete.is_changed(|it| &it.other),
                ));
            }
        }));

        service.modify(|it| it.metadata = "foo".to_owned());
        service.modify(|it| it.highlighting = false);
        service.modify(|it| it.other = 1);
        service.modify(|_| {});
        service.unsubscribe(id);
        service.modify(|it| it.other = 2);

        assert_eq!(
            *events.lock(),
            [
                (true, false, false),
                (false, true, false),
                (false, false, true),
                (false, false, false),
            ]
        );
        assert_eq!(service.state().other, 2);
    }

    #[test]
    fn modify_temporary_restores_state() {
        let service = Arc::new(RsProjectSettingsServiceBase::<TestSettings>::default());
        {
            let _guard = service.modify_temporary(|it| it.other = 5);
            assert_eq!(service.state().other, 5);
        }
        assert_eq!(service.state(), TestSettings::default());

        service.load_state(TestSettings {
            other: 100,
            ..TestSettings::default()
        });
        assert_eq!(service.with_state(|it| it.other), 10);
    }
}
