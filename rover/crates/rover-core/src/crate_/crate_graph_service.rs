//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/CrateGraphService.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_db::RoverDb;
use rustc_hash::FxHashSet;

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

    /// The transitive reverse dependencies ("rdeps") of `crates`, including `crates`
    /// themselves: every crate that can refer to an item of one of `crates`. Cyclic
    /// `[dev-dependencies]` count as dependencies, since the `--cfg=test` crate of a package
    /// can refer to the items of its dev-dependencies. Topologically sorted.
    fn reverse_dependencies_closure(&self, db: &RoverDb, crates: &[CrateRef]) -> Vec<CrateRef> {
        let all_crates = self.top_sorted_crates(db);
        // Crates of one graph are compared by identity; the queried crates by value, as they
        // may come from a previous build of the graph.
        let identity = |crate_: &CrateRef| Arc::as_ptr(crate_).cast::<()>();
        let mut reached: FxHashSet<*const ()> = all_crates
            .iter()
            .filter(|crate_| crates.iter().any(|it| **it == ***crate_))
            .map(identity)
            .collect();
        // A single pass in the topological order reaches all dependents through regular
        // dependencies; a cyclic dev-dependency points forward and needs one more pass.
        let mut changed = true;
        while changed {
            changed = false;
            for crate_ in all_crates.iter() {
                if reached.contains(&identity(crate_)) {
                    continue;
                }
                let depends_on_reached = crate_
                    .dependencies_with_cyclic()
                    .iter()
                    .any(|dep| reached.contains(&identity(&dep.crate_)));
                if depends_on_reached {
                    reached.insert(identity(crate_));
                    changed = true;
                }
            }
        }
        let mut closure: Vec<CrateRef> = all_crates
            .iter()
            .filter(|crate_| reached.contains(&identity(crate_)))
            .cloned()
            .collect();
        for crate_ in crates {
            if !closure.iter().any(|it| **it == **crate_) {
                closure.push(crate_.clone());
            }
        }
        closure
    }
}

pub trait CrateGraphServiceExt {
    fn crate_graph(&self) -> Arc<dyn CrateGraphService>;
}

impl CrateGraphServiceExt for RoverDb {
    fn crate_graph(&self) -> Arc<dyn CrateGraphService> {
        self.service::<dyn CrateGraphService>()
    }
}
