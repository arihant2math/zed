//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/Graph.kt

use std::fmt::Write;

use rustc_hash::FxHashSet;

/// A directed graph stored as node and edge arenas. Nodes and edges are addressed by their
/// index; every node keeps intrusive linked lists of its outgoing and incoming edges, with the
/// most recently added edge first.
#[derive(Debug, Clone)]
pub struct Graph<N, E> {
    nodes: Vec<Node<N>>,
    edges: Vec<Edge<E>>,
}

#[derive(Debug, Clone)]
pub struct Node<N> {
    pub data: N,
    pub index: usize,
    first_out_edge: Option<usize>,
    first_in_edge: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Edge<E> {
    pub source: usize,
    pub target: usize,
    pub data: E,
    pub index: usize,
    next_source_edge: Option<usize>,
    next_target_edge: Option<usize>,
}

impl<E> Edge<E> {
    pub fn incident_node(&self, direction: Direction) -> usize {
        match direction {
            Direction::Outgoing => self.target,
            Direction::Incoming => self.source,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Outgoing,
    Incoming,
}

impl<N, E> Default for Graph<N, E> {
    fn default() -> Self {
        Graph {
            nodes: Vec::new(),
            edges: Vec::new(),
        }
    }
}

impl<N, E> Graph<N, E> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn nodes_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn edges_count(&self) -> usize {
        self.edges.len()
    }

    pub fn get_node(&self, index: usize) -> &Node<N> {
        &self.nodes[index]
    }

    pub fn get_edge(&self, index: usize) -> &Edge<E> {
        &self.edges[index]
    }

    pub fn nodes(&self) -> &[Node<N>] {
        &self.nodes
    }

    pub fn edges(&self) -> &[Edge<E>] {
        &self.edges
    }

    pub fn add_node(&mut self, data: N) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            data,
            index,
            first_out_edge: None,
            first_in_edge: None,
        });
        index
    }

    /// Panics if `source` or `target` is not a node of this graph.
    pub fn add_edge(&mut self, source: usize, target: usize, data: E) -> usize {
        let index = self.edges.len();
        let next_source_edge = self.nodes[source].first_out_edge;
        let next_target_edge = self.nodes[target].first_in_edge;
        self.edges.push(Edge {
            source,
            target,
            data,
            index,
            next_source_edge,
            next_target_edge,
        });
        self.nodes[source].first_out_edge = Some(index);
        self.nodes[target].first_in_edge = Some(index);
        index
    }

    pub fn outgoing_edges(&self, source: usize) -> impl Iterator<Item = &Edge<E>> + '_ {
        self.incident_edges(source, Direction::Outgoing)
    }

    pub fn incoming_edges(&self, target: usize) -> impl Iterator<Item = &Edge<E>> + '_ {
        self.incident_edges(target, Direction::Incoming)
    }

    pub fn incident_edges(&self, node: usize, direction: Direction) -> IncidentEdges<'_, N, E> {
        let node = &self.nodes[node];
        let next = match direction {
            Direction::Outgoing => node.first_out_edge,
            Direction::Incoming => node.first_in_edge,
        };
        IncidentEdges {
            graph: self,
            next,
            direction,
        }
    }

    pub fn for_each_node(&self, f: impl FnMut(&Node<N>)) {
        self.nodes.iter().for_each(f);
    }

    pub fn for_each_edge(&self, f: impl FnMut(&Edge<E>)) {
        self.edges.iter().for_each(f);
    }

    /// Lazily visits the nodes reachable from `start_node` through edges accepted by
    /// `edge_filter`, in depth-first order.
    pub fn depth_first_traversal<F>(
        &self,
        start_node: usize,
        direction: Direction,
        edge_filter: F,
    ) -> DepthFirstTraversal<'_, N, E, F>
    where
        F: FnMut(&Edge<E>) -> bool,
    {
        let mut visited = FxHashSet::default();
        visited.insert(start_node);
        DepthFirstTraversal {
            graph: self,
            direction,
            edge_filter,
            visited,
            stack: vec![start_node],
        }
    }

    /// All nodes in post order, starting with the nodes reachable from `entry_node` and
    /// followed by the remaining nodes in index order.
    pub fn nodes_in_post_order(&self, entry_node: usize, direction: Direction) -> Vec<&Node<N>> {
        let mut visited = FxHashSet::default();
        let mut stack: Vec<(usize, IncidentEdges<'_, N, E>)> = Vec::new();
        let mut result = Vec::with_capacity(self.nodes.len());

        let roots = std::iter::once(entry_node).chain(0..self.nodes.len());
        for root in roots {
            if visited.insert(root) {
                stack.push((root, self.incident_edges(root, direction)));
            }
            while let Some((node, edges)) = stack.last_mut() {
                match edges.next() {
                    Some(edge) => {
                        let incident = edge.incident_node(direction);
                        if visited.insert(incident) {
                            stack.push((incident, self.incident_edges(incident, direction)));
                        }
                    }
                    None => {
                        result.push(&self.nodes[*node]);
                        stack.pop();
                    }
                }
            }
        }

        result
    }
}

pub struct IncidentEdges<'g, N, E> {
    graph: &'g Graph<N, E>,
    next: Option<usize>,
    direction: Direction,
}

impl<'g, N, E> Iterator for IncidentEdges<'g, N, E> {
    type Item = &'g Edge<E>;

    fn next(&mut self) -> Option<&'g Edge<E>> {
        let edge = &self.graph.edges[self.next?];
        self.next = match self.direction {
            Direction::Outgoing => edge.next_source_edge,
            Direction::Incoming => edge.next_target_edge,
        };
        Some(edge)
    }
}

pub struct DepthFirstTraversal<'g, N, E, F> {
    graph: &'g Graph<N, E>,
    direction: Direction,
    edge_filter: F,
    visited: FxHashSet<usize>,
    stack: Vec<usize>,
}

impl<'g, N, E, F> Iterator for DepthFirstTraversal<'g, N, E, F>
where
    F: FnMut(&Edge<E>) -> bool,
{
    type Item = &'g Node<N>;

    fn next(&mut self) -> Option<&'g Node<N>> {
        let next = self.stack.pop()?;
        for edge in self.graph.incident_edges(next, self.direction) {
            if !(self.edge_filter)(edge) {
                continue;
            }
            let incident = edge.incident_node(self.direction);
            if self.visited.insert(incident) {
                self.stack.push(incident);
            }
        }
        Some(&self.graph.nodes[next])
    }
}

pub trait PresentableNodeData {
    fn text(&self) -> String;
}

pub type PresentableGraph<N, E> = Graph<N, E>;

impl<N: PresentableNodeData, E> Graph<N, E> {
    /// Describes the graph in the DOT language, e.g. for rendering with
    /// `dot -Tpng cfg.dot -o cfg.png`.
    pub fn create_dot_description(&self) -> String {
        let mut result = String::from("digraph {\n");
        for edge in &self.edges {
            let source_text = self.nodes[edge.source].data.text().replace('"', "\\\"");
            let target_text = self.nodes[edge.target].data.text().replace('"', "\\\"");
            writeln!(
                result,
                "    \"{}: {}\" -> \"{}: {}\";",
                edge.source, source_text, edge.target, target_text
            )
            .expect("writing to a String cannot fail");
        }
        result.push_str("}\n");
        result
    }

    pub fn depth_first_traversal_trace(&self, start_node: usize) -> String {
        self.depth_first_traversal(start_node, Direction::Outgoing, |_| true)
            .map(|node| node.data.text())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_graph_1() -> Graph<i32, &'static str> {
        let mut graph = Graph::new();
        (1..=4).for_each(|data| {
            graph.add_node(data);
        });
        graph.add_edge(0, 1, "a");
        graph.add_edge(0, 2, "b");
        graph.add_edge(1, 2, "c");
        graph.add_edge(3, 1, "d");
        graph
    }

    fn simple_graph_2() -> Graph<i32, &'static str> {
        let mut graph = Graph::new();
        (1..=6).for_each(|data| {
            graph.add_node(data);
        });
        graph.add_edge(0, 1, "a");
        graph.add_edge(0, 3, "b");
        graph.add_edge(1, 4, "c");
        graph.add_edge(3, 1, "d");
        graph.add_edge(4, 3, "e");
        graph.add_edge(2, 4, "f");
        graph.add_edge(2, 5, "g");
        graph.add_edge(4, 5, "h");
        graph
    }

    fn render<'a>(nodes: impl IntoIterator<Item = &'a Node<i32>>) -> String {
        nodes
            .into_iter()
            .map(|node| node.data.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn depth_first_traversal() {
        let graph = simple_graph_1();
        assert_eq!(
            render(graph.depth_first_traversal(0, Direction::Outgoing, |_| true)),
            "1 2 3"
        );
        let graph = simple_graph_2();
        assert_eq!(
            render(graph.depth_first_traversal(0, Direction::Outgoing, |_| true)),
            "1 2 5 6 4"
        );
        assert_eq!(
            render(graph.depth_first_traversal(5, Direction::Incoming, |_| true)),
            "6 3 5 2 1 4"
        );
        assert_eq!(
            render(graph.depth_first_traversal(0, Direction::Outgoing, |edge| edge.data != "a")),
            "1 4 2 5 6"
        );
    }

    #[test]
    fn post_order() {
        let graph = simple_graph_1();
        assert_eq!(
            render(graph.nodes_in_post_order(0, Direction::Outgoing)),
            "3 2 1 4"
        );
        let graph = simple_graph_2();
        assert_eq!(
            render(graph.nodes_in_post_order(0, Direction::Outgoing)),
            "6 5 2 4 1 3"
        );
    }

    #[test]
    fn edge_lists() {
        let graph = simple_graph_2();
        let outgoing: Vec<_> = graph.outgoing_edges(4).map(|edge| edge.data).collect();
        assert_eq!(outgoing, ["h", "e"]);
        let incoming: Vec<_> = graph.incoming_edges(4).map(|edge| edge.data).collect();
        assert_eq!(incoming, ["f", "c"]);
        assert_eq!(graph.nodes_count(), 6);
        assert_eq!(graph.get_edge(3).incident_node(Direction::Incoming), 3);
    }

    struct Label(&'static str);

    impl PresentableNodeData for Label {
        fn text(&self) -> String {
            self.0.to_owned()
        }
    }

    #[test]
    fn dot_description() {
        let mut graph = PresentableGraph::new();
        let entry = graph.add_node(Label("entry"));
        let exit = graph.add_node(Label("say \"hi\""));
        graph.add_edge(entry, exit, ());
        assert_eq!(
            graph.create_dot_description(),
            "digraph {\n    \"0: entry\" -> \"1: say \\\"hi\\\"\";\n}\n"
        );
        assert_eq!(
            graph.depth_first_traversal_trace(entry),
            "entry\nsay \"hi\""
        );
    }
}
