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
        // The same glob import is often recorded several times, e.g. by `use super::*;` in
        // cfg-alternative modules or by repeatedly expanded macros.
        let is_duplicate = self
            .graph
            .outgoing_edges(source_index)
            .any(|edge| edge.target == target_index && edge.data == visibility);
        if !is_duplicate {
            self.graph.add_edge(source_index, target_index, visibility);
        }
    }

    pub fn edges_count(&self) -> usize {
        self.graph.edges_count()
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

#[cfg(test)]
mod tests {
    use smol_str::SmolStr;

    use super::*;
    use crate::crate_::CratePersistentId;
    use crate::resolve2::{MacroIndex, ModPath};

    fn mod_data(parent: Option<&Arc<ModData>>, name: &str) -> Arc<ModData> {
        let crate_ = CratePersistentId(0);
        let path = match parent {
            Some(parent) => parent.path.append(SmolStr::new(name)),
            None => ModPath::new(crate_, Vec::<SmolStr>::new()),
        };
        ModData::new(
            parent,
            crate_,
            path,
            MacroIndex::new(vec![0]),
            true,
            true,
            false,
            None,
            String::new(),
            None,
            false,
            false,
            false,
            false,
            None,
            false,
            String::new(),
        )
    }

    #[test]
    fn duplicate_glob_imports_are_recorded_once() {
        let root = mod_data(None, "");
        let a = mod_data(Some(&root), "a");
        let b = mod_data(Some(&root), "b");
        let mut graph = GlobImportGraph::new();
        for _ in 0..3 {
            graph.record_glob_import(&a, &b, Visibility::Public);
        }
        graph.record_glob_import(&a, &b, a.visibility_in_self());
        graph.record_glob_import(&b, &a, Visibility::Public);
        graph.record_glob_import(&a, &b, Visibility::Invisible);
        assert_eq!(graph.edges_count(), 3);
        assert!(graph.has_transitive_glob_import(&a, &b));
        assert!(graph.has_transitive_glob_import(&b, &a));
    }
}
