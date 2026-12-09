//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexService.kt

use std::any::Any;
use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::Arc;

use rover_db::RoverDb;
use semver::Version;

pub trait CratesLocalIndexService: Send + Sync + 'static {
    /// `Some` if there is a crate named `crate_name`, `None` if there is not.
    fn get_crate(&self, crate_name: &str) -> Result<Option<CargoRegistryCrate>, Error>;

    /// The names of all crates in the index.
    fn get_all_crate_names(&self) -> Result<Vec<String>, Error>;

    /// Allows downcasting the service to its implementation.
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
}

impl dyn CratesLocalIndexService {
    pub fn get_instance(db: &RoverDb) -> Arc<dyn CratesLocalIndexService> {
        db.service::<dyn CratesLocalIndexService>()
    }

    pub fn get_instance_if_created(db: &RoverDb) -> Option<Arc<dyn CratesLocalIndexService>> {
        db.try_service::<dyn CratesLocalIndexService>()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum Error {
    #[error("CratesLocalIndexService.Error.Updating(Index is being updated)")]
    Updating,
    #[error("CratesLocalIndexService.Error.NotYetLoaded(The index is not yet loaded)")]
    NotYetLoaded,
    #[error("CratesLocalIndexService.Error.Disposed(The service has been disposed)")]
    Disposed,
    #[error(transparent)]
    InternalError(#[from] InternalError),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum InternalError {
    #[error("NoCargoIndex(path={})", .path.display())]
    NoCargoIndex { path: PathBuf },
    #[error("RepoReadError(path={}, message={message})", .path.display())]
    RepoReadError { path: PathBuf, message: String },
    #[error("PersistentHashMapInitError(path={}, message={message})", .path.display())]
    PersistentHashMapInitError { path: PathBuf, message: String },
    #[error("PersistentHashMapWriteError(message={message})")]
    PersistentHashMapWriteError { message: String },
    #[error("PersistentHashMapReadError(message={message})")]
    PersistentHashMapReadError { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoRegistryCrate {
    pub versions: Vec<CargoRegistryCrateVersion>,
}

impl CargoRegistryCrate {
    /// The versions ordered by their semantic version; unparsable versions come first.
    pub fn sorted_versions(&self) -> Vec<CargoRegistryCrateVersion> {
        let mut versions: Vec<_> = self
            .versions
            .iter()
            .map(|version| (version.semantic_version(), version))
            .collect();
        versions.sort_by(|(a, _), (b, _)| match (a, b) {
            (Some(a), Some(b)) => a.cmp_precedence(b),
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
        });
        versions
            .into_iter()
            .map(|(_, version)| version.clone())
            .collect()
    }

    pub fn of(versions: &[&str]) -> CargoRegistryCrate {
        CargoRegistryCrate {
            versions: versions
                .iter()
                .map(|&version| CargoRegistryCrateVersion {
                    version: version.to_owned(),
                    is_yanked: false,
                    features: Vec::new(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoRegistryCrateVersion {
    pub version: String,
    pub is_yanked: bool,
    pub features: Vec<String>,
}

impl CargoRegistryCrateVersion {
    pub fn semantic_version(&self) -> Option<Version> {
        Version::parse(&self.version).ok()
    }
}
