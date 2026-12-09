//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/CrateGraphService.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_db::RoverDb;

use crate::crate_::crate_::CrateRef;
use crate::crate_::crate_persistent_id::CratePersistentId;

/// Describes the project model in terms of *crates*. Should be preferred to
/// `CargoProjectsService` in Rust analysis code (name resolution, type inference, most of the
/// inspections, etc).
///
/// The crate graph is a DAG, i.e. it doesn't have cycles, hence crates can be topologically
/// sorted. Use [`CrateGraphServiceExt::crate_graph`] to get an instance of the service.
///
/// # Relations to the Cargo project model
///
/// A crate is usually a wrapper around a `CargoWorkspace` target.
///
/// ## Duplicated packages
///
/// Multiple Cargo projects can refer to the *same* package, but since the projects are
/// different, there will be several copies of the package. Each copy can have specific
/// *features* and *dependencies* (because of different `Cargo.lock` files in different Cargo
/// projects). The service tries to merge these packages into a single crate, but different
/// dependencies can't be merged, so only one variant is preferred for now.
///
/// ## Cyclic dependencies
///
/// A Cargo package can have a cyclic dependency on itself through `[dev-dependencies]`. It works
/// in Cargo because a Cargo package basically consists of two crates: a "production" crate and a
/// `--cfg=test` crate, so the "test" crate can depend on the "production" one. Cyclic
/// dependencies are removed from the graph because a DAG is needed to topologically sort crates.
pub trait CrateGraphService: Send + Sync {
    /// Topologically sorted list of all crates in the project.
    fn top_sorted_crates(&self, db: &RoverDb) -> Arc<[CrateRef]>;

    /// See [`Crate::id`](crate::crate_::Crate::id).
    fn find_crate_by_id(&self, db: &RoverDb, id: CratePersistentId) -> Option<CrateRef>;

    fn find_crate_by_root_mod(&self, db: &RoverDb, root_mod_file: FileId) -> Option<CrateRef>;
}

pub trait CrateGraphServiceExt {
    fn crate_graph(&self) -> Arc<dyn CrateGraphService>;
}

impl CrateGraphServiceExt for RoverDb {
    fn crate_graph(&self) -> Arc<dyn CrateGraphService> {
        self.service::<dyn CrateGraphService>()
    }
}
