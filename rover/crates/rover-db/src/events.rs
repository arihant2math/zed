use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::RwLock;
use rover_base::ids::FileId;
use rover_cargo::project::model::CargoProject;
use rustc_hash::FxHashMap;

/// Files whose contents changed, were created or were deleted by a write transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilesChanged {
    pub changed: Vec<FileId>,
    pub deleted: Vec<FileId>,
}

/// The Rust structure changed, see [`crate::revision::DbRevisions::rust_structure_rev`]. `file`
/// is `None` for changes not caused by a file edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RustStructureChanged {
    pub file: Option<FileId>,
    /// Whether the change only touched the workspace, so that values computed for the
    /// dependencies stay valid, see [`crate::revision::DbRevisions::deps_structure_stamp`].
    pub in_workspace: bool,
}

/// A Rust file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RustPsiChanged {
    pub file: FileId,
    pub is_structure_modification: bool,
    /// Whether a change that is not a structure modification moved syntax nodes of the file,
    /// so that handles of its nodes kept since before the change are stale, see
    /// [`crate::revision::DbRevisions::rust_structure_stamp`].
    pub moves_nodes: bool,
    /// Whether the file belongs to the workspace: values computed for the dependencies never
    /// refer to its nodes.
    pub in_workspace: bool,
}

/// The Cargo project model changed.
#[derive(Debug, Clone, Default)]
pub struct CargoProjectsChanged {
    pub projects: Vec<Arc<CargoProject>>,
}

/// Plugin settings changed; highlighting must be restarted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettingsChanged;

/// Dumb mode was entered or left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DumbModeChanged {
    pub is_dumb: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

type Listener<E> = Arc<dyn Fn(&E) + Send + Sync>;

/// The listeners of one event type, each a type-erased `Listener<E>`.
type Topic = Vec<(SubscriptionId, Box<dyn Any + Send + Sync>)>;

/// A synchronous, typed broadcast bus replacing IntelliJ's `MessageBus` topics. Every event
/// type is its own topic.
#[derive(Default)]
pub struct EventBus {
    listeners: RwLock<FxHashMap<TypeId, Topic>>,
    next_id: AtomicU64,
}

impl EventBus {
    pub fn new() -> EventBus {
        EventBus::default()
    }

    pub fn subscribe<E: 'static>(
        &self,
        listener: impl Fn(&E) + Send + Sync + 'static,
    ) -> SubscriptionId {
        let id = SubscriptionId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let listener: Listener<E> = Arc::new(listener);
        self.listeners
            .write()
            .entry(TypeId::of::<E>())
            .or_default()
            .push((id, Box::new(listener)));
        id
    }

    pub fn unsubscribe(&self, id: SubscriptionId) {
        let mut listeners = self.listeners.write();
        for topic in listeners.values_mut() {
            topic.retain(|(it, _)| *it != id);
        }
        listeners.retain(|_, topic| !topic.is_empty());
    }

    /// Calls every listener of `E` on the current thread. Listeners may subscribe, unsubscribe
    /// and emit further events.
    pub fn emit<E: 'static>(&self, event: &E) {
        let listeners: Vec<Listener<E>> = match self.listeners.read().get(&TypeId::of::<E>()) {
            Some(topic) => topic
                .iter()
                .filter_map(|(_, listener)| listener.downcast_ref::<Listener<E>>().cloned())
                .collect(),
            None => return,
        };
        for listener in listeners {
            listener(event);
        }
    }

    pub fn has_listeners<E: 'static>(&self) -> bool {
        self.listeners.read().contains_key(&TypeId::of::<E>())
    }
}

impl fmt::Debug for EventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let listeners: usize = self.listeners.read().values().map(Vec::len).sum();
        f.debug_struct("EventBus")
            .field("listeners", &listeners)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn events_are_delivered_by_type() {
        let bus = EventBus::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let id = bus.subscribe::<RustStructureChanged>({
            let seen = seen.clone();
            move |event| seen.lock().unwrap().push(event.file)
        });
        bus.emit(&SettingsChanged);
        bus.emit(&RustStructureChanged {
            file: Some(FileId(1)),
            in_workspace: true,
        });
        assert_eq!(*seen.lock().unwrap(), vec![Some(FileId(1))]);
        bus.unsubscribe(id);
        assert!(!bus.has_listeners::<RustStructureChanged>());
        bus.emit(&RustStructureChanged {
            file: None,
            in_workspace: false,
        });
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn listeners_may_emit() {
        let bus = Arc::new(EventBus::new());
        let seen = Arc::new(Mutex::new(0));
        bus.subscribe::<SettingsChanged>({
            let bus = bus.clone();
            move |_| bus.emit(&DumbModeChanged { is_dumb: true })
        });
        bus.subscribe::<DumbModeChanged>({
            let seen = seen.clone();
            move |_| *seen.lock().unwrap() += 1
        });
        bus.emit(&SettingsChanged);
        assert_eq!(*seen.lock().unwrap(), 1);
    }
}
