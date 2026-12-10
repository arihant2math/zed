//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProcMacroApplicationService.kt

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::experiments::{Experiments, RsExperiments};
use rover_cargo::toolchain::rs_toolchain_base::RsToolchainBase;
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use super::proc_macro_server_pool::{ProcMacroServerPool, ProtocolFormat};

/// The id of a toolchain distribution. Rover always runs next to the toolchain (WSL and remote
/// toolchains are handled by running Rover itself remotely), so it is always local.
const LOCAL_DISTRIBUTION_ID: &str = "Local";

/// Owns the [`ProcMacroServerPool`]s shared by all crates, one per toolchain distribution and
/// expander executable.
#[derive(Debug, Default)]
pub struct ProcMacroApplicationService {
    servers: Mutex<FxHashMap<DistributionIdAndExpanderPath, Arc<ProcMacroServerPool>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DistributionIdAndExpanderPath {
    distribution_id: String,
    needs_version_check: bool,
    protocol: ProtocolFormat,
    proc_macro_expander_path: PathBuf,
}

impl ProcMacroApplicationService {
    pub fn new() -> ProcMacroApplicationService {
        ProcMacroApplicationService::default()
    }

    pub fn get_instance(db: &RoverDb) -> Arc<ProcMacroApplicationService> {
        db.service_or_register(|| Arc::new(ProcMacroApplicationService::new()))
    }

    pub fn get_server(
        &self,
        toolchain: &Arc<dyn RsToolchainBase>,
        needs_version_check: bool,
        protocol: ProtocolFormat,
        proc_macro_expander_path: &Path,
    ) -> Option<Arc<ProcMacroServerPool>> {
        if !ProcMacroApplicationService::is_any_enabled() {
            return None;
        }
        let key = DistributionIdAndExpanderPath {
            distribution_id: distribution_id(&**toolchain).to_owned(),
            needs_version_check,
            protocol,
            proc_macro_expander_path: proc_macro_expander_path.to_path_buf(),
        };
        let mut servers = self.servers.lock();
        let server = servers.entry(key).or_insert_with(|| {
            Arc::new(ProcMacroServerPool::new_with_protocol(
                toolchain.clone(),
                needs_version_check,
                proc_macro_expander_path.to_path_buf(),
                protocol,
            ))
        });
        Some(server.clone())
    }

    /// Drops the servers that are not used by any open project, given the toolchains and
    /// expander executables of all open projects. Called when the toolchain settings change
    /// or a project is closed.
    pub fn remove_unusable_servers(
        &self,
        toolchains: &[Arc<dyn RsToolchainBase>],
        proc_macro_expander_paths: &FxHashSet<PathBuf>,
    ) {
        let distribution_ids: FxHashSet<&str> = toolchains
            .iter()
            .map(|toolchain| distribution_id(&**toolchain))
            .collect();
        let removed: Vec<Arc<ProcMacroServerPool>> = {
            let mut servers = self.servers.lock();
            let unusable: Vec<DistributionIdAndExpanderPath> = servers
                .keys()
                .filter(|key| {
                    !distribution_ids.contains(key.distribution_id.as_str())
                        || !proc_macro_expander_paths.contains(&key.proc_macro_expander_path)
                })
                .cloned()
                .collect();
            unusable
                .iter()
                .filter_map(|key| servers.remove(key))
                .collect()
        };
        // Dispose the pools without the lock
        drop(removed);
    }

    pub fn is_fully_enabled() -> bool {
        ProcMacroApplicationService::is_function_like_enabled()
            && ProcMacroApplicationService::is_derive_enabled()
            && ProcMacroApplicationService::is_attr_enabled()
    }

    pub fn is_any_enabled() -> bool {
        ProcMacroApplicationService::is_function_like_enabled()
            || ProcMacroApplicationService::is_derive_enabled()
            || ProcMacroApplicationService::is_attr_enabled()
    }

    pub fn is_function_like_enabled() -> bool {
        ProcMacroApplicationService::is_kind_enabled(RsExperiments::FN_LIKE_PROC_MACROS)
    }

    pub fn is_derive_enabled() -> bool {
        ProcMacroApplicationService::is_kind_enabled(RsExperiments::DERIVE_PROC_MACROS)
    }

    pub fn is_attr_enabled() -> bool {
        ProcMacroApplicationService::is_kind_enabled(RsExperiments::ATTR_PROC_MACROS)
    }

    /// Whether the proc macros of the kind toggled by `kind_feature_id` are expanded: proc
    /// macro artifacts are only built together with build scripts, and every kind is on unless
    /// proc macros are switched off as a whole or just that kind is.
    pub fn is_kind_enabled(kind_feature_id: &str) -> bool {
        enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS)
            && enabled(RsExperiments::PROC_MACROS)
            && enabled(kind_feature_id)
    }
}

fn enabled(feature_id: &str) -> bool {
    Experiments::is_feature_enabled(feature_id)
}

fn distribution_id(_toolchain: &dyn RsToolchainBase) -> &'static str {
    LOCAL_DISTRIBUTION_ID
}
