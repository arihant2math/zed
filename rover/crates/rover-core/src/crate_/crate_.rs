//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/Crate.kt

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use indexmap::IndexSet;
use rover_base::ids::FileId;
use rover_base::user_data::UserDataMap;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{
    CargoWorkspace, Edition, FeatureState, PackageOrigin, ProcMacroArtifact, Target, TargetKind,
};
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};
use rustc_hash::FxHashMap;

use crate::crate_::crate_persistent_id::CratePersistentId;
use crate::psi::element::PsiElement;
use crate::psi::rs_file::RsFile;

/// A shared handle to a [`Crate`]. Two handles are equal if they refer to the same crate, even
/// if the crate was re-created by a crate graph rebuild.
pub type CrateRef = Arc<dyn Crate>;

/// An immutable object describes a *crate* from the *rustc* point of view.
/// In a Cargo-based project this is usually a wrapper around a `CargoWorkspace` target.
pub trait Crate: Send + Sync {
    /// This id can be saved to a disk and then used to find the crate via
    /// [`CrateGraphService::find_crate_by_id`](crate::crate_::CrateGraphService::find_crate_by_id).
    /// Can be `None` for crates that are not represented in the physical filesystem and can't be
    /// retrieved using `find_crate_by_id`, or for invalid crates (without a root module).
    fn id(&self) -> Option<CratePersistentId>;

    fn edition(&self) -> Edition;

    fn cargo_project(&self) -> Option<Arc<CargoProject>>;

    fn cargo_workspace(&self) -> Option<CargoWorkspace>;

    fn cargo_target(&self) -> Option<Target>;

    fn kind(&self) -> &TargetKind;

    fn origin(&self) -> PackageOrigin;

    fn cfg_options(&self) -> &CfgOptions;

    fn features(&self) -> &FxHashMap<String, FeatureState>;

    /// `true` if there isn't a custom build script (`build.rs`) in the package or if the build
    /// script is successfully evaluated (hence [`Crate::cfg_options`] is filled). The value
    /// affects `#[cfg()]` and `#[cfg_attr()]` attributes evaluation.
    fn evaluate_unknown_cfg_to_false(&self) -> bool;

    /// A map of compile-time environment variables, needed for `env!("FOO")` macros expansion.
    fn env(&self) -> &FxHashMap<String, String>;

    /// Represents the `OUT_DIR` compile-time environment variable. Used for `env!("OUT_DIR")`
    /// macros expansion.
    fn out_dir(&self) -> Option<FileId>;

    /// Direct dependencies.
    fn dependencies(&self) -> &[Dependency];

    /// All dependencies (including transitive) of this crate. Topologically sorted.
    fn flat_dependencies(&self) -> &IndexSet<CrateRef>;

    /// Other crates that depend on this crate.
    fn reverse_dependencies(&self) -> Vec<CrateRef>;

    /// A cargo package can have cyclic dependencies through `[dev-dependencies]` (see
    /// [`CrateGraphService`](crate::crate_::CrateGraphService) docs). Cyclic dependencies are not
    /// contained in [`Crate::dependencies`], [`Crate::flat_dependencies`] or
    /// [`Crate::reverse_dependencies`].
    fn dependencies_with_cyclic(&self) -> Vec<Dependency> {
        self.dependencies().to_vec()
    }

    /// A cargo package can have cyclic dependencies through `[dev-dependencies]` (see
    /// [`CrateGraphService`](crate::crate_::CrateGraphService) docs).
    fn has_cyclic_dev_dependencies(&self) -> bool {
        false
    }

    /// A root module of the crate, also known as "crate root". Usually it's `main.rs` or
    /// `lib.rs`. Use carefully: can be `None` or point to a file that no longer exists.
    fn root_mod_file(&self) -> Option<FileId>;

    fn root_mod(&self, db: &RoverDb) -> Option<RsFile>;

    fn are_doctests_enabled(&self) -> bool;

    /// A name to display to a user.
    fn presentable_name(&self) -> String;

    /// A name that can be used as a valid Rust identifier. Usually it is
    /// [`Crate::presentable_name`] with "-" chars replaced to "_".
    ///
    /// NOTE that a Rust crate doesn't have any kind of "global" name. The actual crate name can be
    /// different in a particular dependent crate. Use [`Dependency::norm_name`] instead.
    fn norm_name(&self) -> String;

    /// A procedural macro compiler artifact (compiled binary).
    /// Non-`None` only if this crate is a procedural macro, the crate is successfully compiled
    /// during the Cargo sync phase and the `EVALUATE_BUILD_SCRIPTS` experimental feature is
    /// enabled.
    fn proc_macro_artifact(&self) -> Option<ProcMacroArtifact>;

    /// Arbitrary data attached to the crate.
    fn user_data(&self) -> &UserDataMap;

    /// `true` for `FakeDetachedCrate` and `FakeInvalidCrate`: crates that don't come from the
    /// project model.
    fn is_fake(&self) -> bool {
        false
    }
}

/// The key of the value of `ns` cached for `crate_`, `None` for crates without an id. A doctest
/// crate is made anew, with a new id, for every version of its doctest, so its values belong to
/// the tree of the doctest and go with it.
pub fn crate_cache_key(db: &RoverDb, ns: CacheNs, crate_: &dyn Crate) -> Option<CacheKey> {
    let id = crate_.id()?;
    if crate_.root_mod_file().is_none()
        && let Some(root_mod) = crate_.root_mod(db)
    {
        return Some(CacheKey::new(ns, root_mod.tree_id()));
    }
    Some(CacheKey::new(ns, id))
}

impl PartialEq for dyn Crate + '_ {
    fn eq(&self, other: &Self) -> bool {
        if std::ptr::addr_eq(self, other) {
            return true;
        }
        match (self.cargo_target(), other.cargo_target()) {
            (Some(target), Some(other_target)) => target == other_target && self.id() == other.id(),
            _ => false,
        }
    }
}

impl Eq for dyn Crate + '_ {}

impl Hash for dyn Crate + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.cargo_target().hash(state);
        self.id().hash(state);
    }
}

impl fmt::Debug for dyn Crate + '_ {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_fake() {
            f.write_str(&self.presentable_name())
        } else {
            write!(f, "{}({})", self.presentable_name(), self.kind().name())
        }
    }
}

#[derive(Debug, Clone)]
pub struct Dependency {
    /// A name of the dependency that can be used in `extern crate name;` or in absolute paths.
    pub norm_name: String,
    pub crate_: CrateRef,
}

impl Dependency {
    pub fn new(norm_name: impl Into<String>, crate_: CrateRef) -> Dependency {
        Dependency {
            norm_name: norm_name.into(),
            crate_,
        }
    }
}

impl PartialEq for Dependency {
    fn eq(&self, other: &Dependency) -> bool {
        self.norm_name == other.norm_name && *self.crate_ == *other.crate_
    }
}

impl Eq for Dependency {}

impl Hash for Dependency {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.norm_name.hash(state);
        (*self.crate_).hash(state);
    }
}

pub trait CrateExt {
    fn find_dependency(&self, norm_name: &str) -> Option<CrateRef>;

    fn has_transitive_dependency_or_self(&self, other: &CrateRef) -> bool;

    fn as_not_fake(&self) -> Option<CrateRef>;
}

impl CrateExt for CrateRef {
    fn find_dependency(&self, norm_name: &str) -> Option<CrateRef> {
        self.dependencies()
            .iter()
            .find(|dependency| dependency.norm_name == norm_name)
            .map(|dependency| dependency.crate_.clone())
    }

    fn has_transitive_dependency_or_self(&self, other: &CrateRef) -> bool {
        other == self || self.flat_dependencies().contains(other)
    }

    fn as_not_fake(&self) -> Option<CrateRef> {
        (!self.is_fake()).then(|| self.clone())
    }
}
