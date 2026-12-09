use std::any::{Any, TypeId, type_name};
use std::fmt;
use std::sync::Arc;

use parking_lot::RwLock;
use rustc_hash::FxHashMap;

/// Typed per-database service slots replacing `project.service<T>()`. Service types may be
/// unsized, so trait objects such as `dyn CargoProjectsService` can be registered too.
#[derive(Default)]
pub struct ServiceRegistry {
    services: RwLock<FxHashMap<TypeId, Box<dyn Any + Send + Sync>>>,
}

impl ServiceRegistry {
    pub fn new() -> ServiceRegistry {
        ServiceRegistry::default()
    }

    /// Registers `service`, returning the previously registered instance.
    pub fn register<T>(&self, service: Arc<T>) -> Option<Arc<T>>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services
            .write()
            .insert(TypeId::of::<T>(), Box::new(service))
            .and_then(|previous| previous.downcast::<Arc<T>>().ok())
            .map(|previous| *previous)
    }

    pub fn get<T>(&self) -> Option<Arc<T>>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services
            .read()
            .get(&TypeId::of::<T>())
            .and_then(|service| service.downcast_ref::<Arc<T>>())
            .cloned()
    }

    /// The registered `T`, registering the result of `init` if there is none. `init` runs
    /// without holding the registry lock, so it may look up other services; if another thread
    /// registers a `T` meanwhile, that instance wins.
    pub fn get_or_register<T>(&self, init: impl FnOnce() -> Arc<T>) -> Arc<T>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        if let Some(service) = self.get::<T>() {
            return service;
        }
        let service = init();
        let mut services = self.services.write();
        let slot = services
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(service));
        slot.downcast_ref::<Arc<T>>().cloned().unwrap_or_else(|| {
            unreachable!("service slot of {} has a foreign type", type_name::<T>())
        })
    }

    pub fn remove<T>(&self) -> Option<Arc<T>>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services
            .write()
            .remove(&TypeId::of::<T>())
            .and_then(|service| service.downcast::<Arc<T>>().ok())
            .map(|service| *service)
    }

    pub fn contains<T>(&self) -> bool
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services.read().contains_key(&TypeId::of::<T>())
    }
}

impl fmt::Debug for ServiceRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceRegistry")
            .field("len", &self.services.read().len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    trait Greeter: Send + Sync {
        fn greet(&self) -> &'static str;
    }

    struct Hello;

    impl Greeter for Hello {
        fn greet(&self) -> &'static str {
            "hello"
        }
    }

    #[test]
    fn sized_and_unsized_services() {
        let registry = ServiceRegistry::new();
        assert!(registry.get::<u32>().is_none());
        assert!(registry.register(Arc::new(5u32)).is_none());
        assert_eq!(registry.register(Arc::new(6u32)).as_deref(), Some(&5));
        assert_eq!(registry.get::<u32>().as_deref(), Some(&6));

        registry.register::<dyn Greeter>(Arc::new(Hello));
        assert_eq!(registry.get::<dyn Greeter>().unwrap().greet(), "hello");
        assert!(registry.contains::<dyn Greeter>());
        assert!(registry.remove::<dyn Greeter>().is_some());
        assert!(!registry.contains::<dyn Greeter>());
    }

    #[test]
    fn get_or_register_keeps_the_first_instance() {
        let registry = ServiceRegistry::new();
        let first = registry.get_or_register(|| Arc::new(String::from("first")));
        let second = registry.get_or_register(|| Arc::new(String::from("second")));
        assert!(Arc::ptr_eq(&first, &second));
    }
}
