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
pub mod preserved;
pub mod relocate;
pub mod revision;
pub mod services;
pub mod stubs;

pub use crate::cache::{CacheKey, CacheNs, CacheOwner, Deps, ProjectCache, drop_in_background};
pub use crate::db::{AppliedChange, Change, ChangeError, DbSnapshot, RoverDb, StructureChange};
pub use crate::index::{GlobalSearchScope, IndexNotReady, StubIndex};
pub use crate::preserved::{PreservedCache, PreservedKey, PreservedStats, Rebind};
pub use crate::relocate::{Relocate, TreeRelocation};
pub use crate::revision::DbRevisions;
