//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/GlobImportGraph.kt

use std::sync::Arc;

use rover_base::graph::{Direction, Graph};
use rustc_hash::FxHashMap;

use crate::resolve2::{ModData, Visibility};

/// The glob imports between the modules of a crate: an edge `source -> target` means that
/// `source` contains `use target::*;` with the visibility of the edge.
#[derive(Default)]
pub struct GlobImportGraph {
    graph: Graph<Arc<ModData>, Visibility>,
    mod_data_to_index: FxHashMap<Arc<ModData>, usize>,
}

impl GlobImportGraph {
    pub fn new() -> Self {
        Self::default()
    }

    fn get_index(&mut self, mod_data: &ModData) -> usize {
        if let Some(&index) = self.mod_data_to_index.get(mod_data) {
            return index;
        }
        let mod_data = mod_data.arc();
        let index = self.graph.add_node(Arc::clone(&mod_data));
        self.mod_data_to_index.insert(mod_data, index);
        index
    }

    pub fn record_glob_import(
        &mut self,
        source: &ModData,
        target: &ModData,
        visibility: Visibility,
    ) {
        if visibility.is_invisible() {
            return;
        }
        let source_index = self.get_index(source);
        let target_index = self.get_index(target);
        self.graph.add_edge(source_index, target_index, visibility);
    }

    /// Whether `source` glob-imports `target`, directly or through a chain of glob imports
    /// visible from `source`.
    pub fn has_transitive_glob_import(&self, source: &ModData, target: &ModData) -> bool {
        let Some(&source_index) = self.mod_data_to_index.get(source) else {
            return false;
        };
        self.graph
            .depth_first_traversal(source_index, Direction::Outgoing, |edge| {
                edge.data.is_visible_from_mod(source)
            })
            .any(|node| *node.data == *target)
    }
}
