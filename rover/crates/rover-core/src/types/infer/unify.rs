//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Unify.kt

use std::cell::RefCell;
use std::hash::Hash;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::utils::snapshot::{Snapshot, Snapshotable, UndoLog, Undoable};

/// A key of a [`UnificationTable`], e.g. an inference variable.
pub trait Node: Clone + Eq + Hash + 'static {}

impl<T: Clone + Eq + Hash + 'static> Node for T {}

/// The parent of a node in a [`UnificationTable`]: either another node (a redirect) or, for a
/// root, its value and rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeOrValue<K, V> {
    Node(K),
    Value(VarValue<V>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VarValue<V> {
    pub value: Option<V>,
    pub rank: u32,
}

impl<V> VarValue<V> {
    pub fn new(value: Option<V>, rank: u32) -> VarValue<V> {
        VarValue { value, rank }
    }
}

impl<V> Default for VarValue<V> {
    fn default() -> VarValue<V> {
        VarValue {
            value: None,
            rank: 0,
        }
    }
}

/// [`UnificationTable`] is map from `K` to `V` with additional ability to redirect certain `K`'s
/// to a single `V` en-masse with the help of disjoint set union.
///
/// We implement Tarjan's union-find algorithm: when two keys are unified, one of them is
/// converted into a "redirect" pointing at the other. These redirects form a DAG: the roots of
/// the DAG (nodes that are not redirected) are each associated with a value of type `V` and a
/// rank. The rank is used to keep the DAG relatively balanced, which helps keep the running time
/// of the algorithm under control. For more information, see
/// [Disjoint-set data structure](https://en.wikipedia.org/wiki/Disjoint-set_data_structure).
///
/// A key that was never touched is a root without a value.
pub struct UnificationTable<K, V> {
    undo_log: UndoLog,
    parents: Rc<RefCell<FxHashMap<K, NodeOrValue<K, V>>>>,
}

/// A root of the DAG together with its value and rank.
struct Root<K, V> {
    key: K,
    var_value: VarValue<V>,
}

impl<K, V> Default for UnificationTable<K, V> {
    fn default() -> UnificationTable<K, V> {
        UnificationTable {
            undo_log: UndoLog::new(),
            parents: Rc::default(),
        }
    }
}

impl<K, V> Snapshotable for UnificationTable<K, V> {
    fn undo_log(&self) -> &UndoLog {
        &self.undo_log
    }
}

impl<K: Node, V: Clone + PartialEq + 'static> UnificationTable<K, V> {
    pub fn new() -> UnificationTable<K, V> {
        UnificationTable::default()
    }

    fn get(&self, key: &K) -> Root<K, V> {
        let parent = self.parents.borrow().get(key).cloned();
        match parent {
            Some(NodeOrValue::Node(parent)) => {
                let root = self.get(&parent);
                if parent != root.key {
                    self.log_node_state(key);
                    self.parents
                        .borrow_mut()
                        .insert(key.clone(), NodeOrValue::Node(root.key.clone()));
                }
                root
            }
            Some(NodeOrValue::Value(var_value)) => Root {
                key: key.clone(),
                var_value,
            },
            None => Root {
                key: key.clone(),
                var_value: VarValue::default(),
            },
        }
    }

    fn set_value(&self, root: &Root<K, V>, value: V) {
        self.log_node_state(&root.key);
        self.parents.borrow_mut().insert(
            root.key.clone(),
            NodeOrValue::Value(VarValue::new(Some(value), root.var_value.rank)),
        );
    }

    fn unify(&self, root_a: Root<K, V>, root_b: Root<K, V>, new_value: Option<V>) -> K {
        let rank_a = root_a.var_value.rank;
        let rank_b = root_b.var_value.rank;
        if rank_a > rank_b {
            // a has greater rank, so a should become b's parent, i.e., b should redirect to a.
            self.redirect_root(rank_a, root_b, root_a, new_value)
        } else if rank_a < rank_b {
            // b has greater rank, so a should redirect to b.
            self.redirect_root(rank_b, root_a, root_b, new_value)
        } else {
            // If equal, redirect one to the other and increment the other's rank.
            self.redirect_root(rank_a + 1, root_a, root_b, new_value)
        }
    }

    fn redirect_root(
        &self,
        new_rank: u32,
        old_root: Root<K, V>,
        new_root: Root<K, V>,
        new_value: Option<V>,
    ) -> K {
        self.log_node_state(&new_root.key);
        self.log_node_state(&old_root.key);
        let mut parents = self.parents.borrow_mut();
        parents.insert(old_root.key, NodeOrValue::Node(new_root.key.clone()));
        parents.insert(
            new_root.key.clone(),
            NodeOrValue::Value(VarValue::new(new_value, new_rank)),
        );
        new_root.key
    }

    pub fn find_root(&self, key: &K) -> K {
        self.get(key).key
    }

    pub fn find_value(&self, key: &K) -> Option<V> {
        self.get(key).var_value.value
    }

    /// Unifies two keys. Unifying keys with distinct values is a bug of the caller, which must
    /// check the values first.
    pub fn unify_var_var(&self, key1: &K, key2: &K) -> K {
        let node1 = self.get(key1);
        let node2 = self.get(key2);

        if node1.key == node2.key {
            return node1.key;
        }

        let new_value = match (&node1.var_value.value, &node2.var_value.value) {
            (Some(value1), Some(value2)) => {
                if value1 != value2 {
                    tracing::error!("unification error");
                }
                Some(value1.clone())
            }
            (Some(value), None) | (None, Some(value)) => Some(value.clone()),
            (None, None) => None,
        };

        self.unify(node1, node2, new_value)
    }

    /// Sets the value of the root of `key`. Overwriting a distinct value is a bug of the caller,
    /// which must check the values first.
    pub fn unify_var_value(&self, key: &K, value: V) {
        let node = self.get(key);
        if node
            .var_value
            .value
            .as_ref()
            .is_some_and(|old| *old != value)
        {
            tracing::error!("unification error");
            return;
        }

        self.set_value(&node, value);
    }

    fn log_node_state(&self, node: &K) {
        let old_parent = self.parents.borrow().get(node).cloned();
        self.undo_log.log_change(SetParent {
            parents: Rc::clone(&self.parents),
            node: node.clone(),
            old_parent,
        });
    }

    pub fn start_snapshot(&self) -> Box<dyn Snapshot> {
        self.undo_log.start_snapshot()
    }
}

/// Restores the parent of a node; `None` means the node was never touched.
struct SetParent<K, V> {
    parents: Rc<RefCell<FxHashMap<K, NodeOrValue<K, V>>>>,
    node: K,
    old_parent: Option<NodeOrValue<K, V>>,
}

impl<K: Node, V> Undoable for SetParent<K, V> {
    fn undo(&mut self) {
        let mut parents = self.parents.borrow_mut();
        match self.old_parent.take() {
            Some(old_parent) => {
                parents.insert(self.node.clone(), old_parent);
            }
            None => {
                parents.remove(&self.node);
            }
        }
    }
}
