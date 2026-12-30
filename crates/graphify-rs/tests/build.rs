use std::collections::HashSet;

use graphify_rs::build::build;
use graphify_rs::schema::{Confidence, Edge, FileExtraction, Node};
use serde_json::{Value, json};

fn node(id: &str, label: &str, source_file: &str) -> Node {
    Node {
        id: id.to_owned(),
        label: label.to_owned(),
        source_file: source_file.to_owned(),
        ..Node::default()
    }
}

fn edge(source: &str, target: &str, relation: &str, line: u32) -> Edge {
    Edge {
        source: source.to_owned(),
        target: target.to_owned(),
        relation: relation.to_owned(),
        source_file: "a.rs".to_owned(),
        source_location: Some(format!("L{line}")),
        ..Edge::default()
    }
}

fn graph(nodes: Vec<Node>, edges: Vec<Edge>) -> Value {
    let extraction = FileExtraction {
        nodes,
        edges,
        ..FileExtraction::default()
    };
    serde_json::to_value(build(vec![extraction])).unwrap()
}

fn column<'v>(items: &'v Value, field: &str) -> Vec<&'v str> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_str().unwrap())
        .collect()
}

#[test]
fn output_satisfies_the_schema() {
    let graph = graph(
        vec![node("b", "Bé()", "a.rs"), node("a", "a.rs", "a.rs")],
        vec![
            edge("a", "b", "contains", 3),
            edge("a", "serde", "imports_from", 1),
            edge("ghost", "serde", "imports", 1),
            edge("a", "ghost", "calls", 2),
        ],
    );
    let ids: HashSet<&str> = column(&graph["nodes"], "id").into_iter().collect();
    for field in ["id", "label", "file_type", "source_file", "norm_label"] {
        assert_eq!(column(&graph["nodes"], field).len(), 3, "{field}");
    }
    for field in ["source", "target", "relation", "confidence", "source_file"] {
        assert_eq!(column(&graph["links"], field).len(), 2, "{field}");
    }
    for link in graph["links"].as_array().unwrap() {
        assert!(ids.contains(link["source"].as_str().unwrap()), "{link}");
        assert!(ids.contains(link["target"].as_str().unwrap()), "{link}");
        assert_eq!(link["confidence_score"], 1.0);
    }
    assert_eq!(graph["nodes"][1]["norm_label"], "be()");
    assert_eq!(
        graph["nodes"][2],
        json!({
            "id": "serde", "label": "serde", "norm_label": "serde", "file_type": "concept",
            "type": "external", "external": true, "source_file": ""
        })
    );
    assert_eq!(
        graph["graph"],
        json!({"schema_version": 1, "graphify_version": "0.9.137"})
    );
}

#[test]
fn last_duplicate_node_wins() {
    let graph = graph(
        vec![node("x", "Old", "a.rs"), node("x", "New", "b.rs")],
        vec![],
    );
    assert_eq!(column(&graph["nodes"], "label"), ["New"]);
    assert_eq!(column(&graph["nodes"], "source_file"), ["b.rs"]);
}

#[test]
fn colliding_file_labels_get_the_shortest_unique_suffix() {
    let graph = graph(
        vec![
            node("1", "mod.rs", "a/x/mod.rs"),
            node("2", "mod.rs", "b/x/mod.rs"),
            node("3", "mod.rs", "mod.rs"),
            node("4", "mod.rs", "c/mod.rs"),
            node("5", "lib.rs", "a/x/lib.rs"),
            node("6", "Thing", "a/x/mod.rs"),
        ],
        vec![],
    );
    assert_eq!(
        column(&graph["nodes"], "label"),
        [
            "a/x/mod.rs",
            "b/x/mod.rs",
            "mod.rs",
            "c/mod.rs",
            "lib.rs",
            "Thing"
        ]
    );
}

#[test]
fn parallel_edges_fold_into_also_seen() {
    let inferred = Edge {
        confidence: Confidence::Inferred,
        confidence_score: Some(0.85),
        ..edge("a", "b", "calls", 9)
    };
    let graph = graph(
        vec![node("a", "a()", "a.rs"), node("b", "b()", "a.rs")],
        vec![
            edge("a", "b", "calls", 5),
            edge("a", "b", "calls", 7),
            edge("a", "b", "calls", 5),
            edge("a", "b", "calls", 7),
            inferred,
            edge("a", "b", "references", 5),
        ],
    );
    assert_eq!(column(&graph["links"], "relation"), ["calls", "references"]);
    assert_eq!(graph["links"][0]["source_location"], "L5");
    assert_eq!(
        graph["links"][0]["also_seen"],
        json!([
            {"confidence": "INFERRED", "confidence_score": 0.85, "source_file": "a.rs", "source_location": "L9"},
            {"confidence": "EXTRACTED", "source_file": "a.rs", "source_location": "L7"}
        ])
    );
    assert_eq!(graph["links"][1].get("also_seen"), None);
}

#[test]
fn runtime_import_clears_type_only() {
    let type_only = Edge {
        type_only: true,
        ..edge("a", "b", "imports", 1)
    };
    let nodes = || vec![node("a", "a.py", "a.py"), node("b", "b.py", "b.py")];
    let mixed = graph(
        nodes(),
        vec![type_only.clone(), edge("a", "b", "imports", 2)],
    );
    assert_eq!(mixed["links"][0].get("type_only"), None);
    let pure = graph(nodes(), vec![type_only.clone(), type_only]);
    assert_eq!(pure["links"][0]["type_only"], true);
}

#[test]
fn missing_scores_default_by_confidence() {
    let with = |relation: &str, confidence| Edge {
        confidence,
        ..edge("a", "a", relation, 1)
    };
    let graph = graph(
        vec![node("a", "a.rs", "a.rs")],
        vec![
            with("r1", Confidence::Extracted),
            with("r2", Confidence::Inferred),
            with("r3", Confidence::Ambiguous),
        ],
    );
    let scores: Vec<f64> = graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| link["confidence_score"].as_f64().unwrap())
        .collect();
    assert_eq!(scores, [1.0, 0.55, 0.2]);
}
