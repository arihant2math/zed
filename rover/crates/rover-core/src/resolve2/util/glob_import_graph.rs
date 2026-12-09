//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/GlobImportGraph.kt

use rover_base::graph::Graph;
use rustc_hash::FxHashMap;

use crate::resolve2::{ModData, Visibility};

/// The glob imports between the modules of a crate: an edge `source -> target` means that
/// `source` contains `use target::*;` with the visibility of the edge.
#[derive(Default)]
pub struct GlobImportGraph {
    graph: Graph<ModData, Visibility>,
    mod_data_to_index: FxHashMap<ModData, usize>,
}

impl GlobImportGraph {
    pub fn new() -> Self {
        Self::default()
    }

    fn get_index(&mut self, mod_data: &ModData) -> usize {
        todo!()
    }

    pub fn record_glob_import(
        &mut self,
        source: &ModData,
        target: &ModData,
        visibility: Visibility,
    ) {
        todo!()
    }

    /// Whether `source` glob-imports `target`, directly or through a chain of glob imports
    /// visible from `source`.
    pub fn has_transitive_glob_import(&self, source: &ModData, target: &ModData) -> bool {
        todo!()
    }
}
