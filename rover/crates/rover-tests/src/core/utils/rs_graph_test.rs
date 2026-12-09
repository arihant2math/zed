//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/RsGraphTest.kt

use rover_base::graph::{Direction, Graph};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn simple_graph_1() -> Graph<i32, &'static str> {
    let mut graph = Graph::new();
    for it in 1..=4 {
        graph.add_node(it);
    }
    graph.add_edge(0, 1, "a");
    graph.add_edge(0, 2, "b");
    graph.add_edge(1, 2, "c");
    graph.add_edge(3, 1, "d");
    graph
}

fn simple_graph_2() -> Graph<i32, &'static str> {
    let mut graph = Graph::new();
    for it in 1..=6 {
        graph.add_node(it);
    }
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

fn depth_first(graph: &Graph<i32, &'static str>) -> String {
    graph
        .depth_first_traversal(0, Direction::Outgoing, |_| true)
        .map(|it| it.data.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn postorder(graph: &Graph<i32, &'static str>) -> String {
    graph
        .nodes_in_post_order(0, Direction::Outgoing)
        .iter()
        .map(|it| it.data.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn test_graph_depth_traversal_1(_: &MethodContext<'_>) {
    assert_eq!("1 2 3", depth_first(&simple_graph_1()));
}

fn test_graph_depth_traversal_2(_: &MethodContext<'_>) {
    assert_eq!("1 2 5 6 4", depth_first(&simple_graph_2()));
}

fn test_graph_postorder_1(_: &MethodContext<'_>) {
    assert_eq!("3 2 1 4", postorder(&simple_graph_1()));
}

fn test_graph_postorder_2(_: &MethodContext<'_>) {
    assert_eq!("6 5 2 4 1 3", postorder(&simple_graph_2()));
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsGraphTest",
        [
            test_graph_depth_traversal_1,
            test_graph_depth_traversal_2,
            test_graph_postorder_1,
            test_graph_postorder_2
        ]
    );
}
