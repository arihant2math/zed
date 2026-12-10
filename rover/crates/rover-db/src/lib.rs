//! The incremental query database: files, syntax trees, stubs and indices, cached values,
//! services and events of a project, replacing the IntelliJ platform services intellij-rust
//! builds on.

pub mod cache;
pub mod db;
pub mod edit;
pub mod events;
pub mod files;
pub mod index;
pub mod macro_overlay;
pub mod persistent;
pub mod relocate;
pub mod revision;
pub mod services;
pub mod stubs;

pub use crate::cache::{CacheKey, CacheNs, CacheOwner, Deps, ProjectCache};
pub use crate::db::{AppliedChange, Change, ChangeError, DbSnapshot, RoverDb};
pub use crate::index::{GlobalSearchScope, IndexNotReady, StubIndex};
pub use crate::relocate::{Relocate, TreeRelocation};
pub use crate::revision::DbRevisions;
