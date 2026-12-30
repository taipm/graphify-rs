use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::{Extracted, extract_graph};
use serde_json::{Map, Value};

const NODE_FIELDS: [&str; 10] = [
    "id",
    "label",
    "file_type",
    "source_file",
    "source_location",
    "_callable",
    "_callable_class",
    "metadata",
    "type",
    "norm_label",
];
const EDGE_FIELDS: [&str; 10] = [
    "source",
    "target",
    "relation",
    "context",
    "confidence",
    "confidence_score",
    "source_file",
    "source_location",
    "weight",
    "metadata",
];

struct Corpus(PathBuf);

impl Corpus {
    fn empty(name: &str) -> Self {
        let root = env::temp_dir().join(format!("graphify-rs-swift-{name}-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn fixture(name: &str) -> Self {
        let corpus = Self::empty(name);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/swift");
        copy_tree(&fixture, &corpus.0);
        corpus
    }

    fn extract(&self) -> Extracted {
        extract_graph(&self.0, &discover(&self.0).files)
    }
}

impl Drop for Corpus {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else if entry.path().extension().and_then(|ext| ext.to_str()) != Some("json") {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn drop_community(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("community");
            map.remove("community_name");
            map.remove("built_at_commit");
            for child in map.values_mut() {
                drop_community(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                drop_community(item);
            }
        }
        _ => {}
    }
}

fn rows(items: &Value, fields: &[&str]) -> BTreeSet<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let kept: Map<String, Value> = fields
                .iter()
                .filter_map(|field| Some(((*field).to_owned(), item.get(*field)?.clone())))
                .collect();
            Value::from(kept).to_string()
        })
        .collect()
}

fn assert_same_rows(ours: &Value, golden: &Value, fields: &[&str]) {
    let (ours, golden) = (rows(ours, fields), rows(golden, fields));
    let missing: Vec<&String> = golden.difference(&ours).collect();
    let extra: Vec<&String> = ours.difference(&golden).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing: {missing:#?}\nextra: {extra:#?}"
    );
}

fn golden() -> Value {
    let mut value: Value =
        serde_json::from_str(include_str!("fixtures/swift/graph.golden.json")).unwrap();
    drop_community(&mut value);
    value
}

#[test]
fn kit_nodes_match_python_graphify() {
    let extracted = Corpus::fixture("golden-nodes").extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    let mut graph = serde_json::to_value(extracted.graph).unwrap();
    drop_community(&mut graph);
    let expected = golden();
    let ids: HashSet<&str> = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    let golden_ids: HashSet<&str> = expected["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, golden_ids);
    assert_same_rows(&graph["nodes"], &expected["nodes"], &NODE_FIELDS);
}

#[test]
fn kit_edges_match_python_graphify() {
    let extracted = Corpus::fixture("golden-edges").extract();
    let mut graph = serde_json::to_value(extracted.graph).unwrap();
    drop_community(&mut graph);
    let triples = |graph: &Value| {
        graph["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edge| edge["confidence"] == "EXTRACTED" || edge["confidence"] == "INFERRED")
            .map(|edge| {
                (
                    edge["source"].as_str().unwrap().to_owned(),
                    edge["target"].as_str().unwrap().to_owned(),
                    edge["relation"].as_str().unwrap().to_owned(),
                )
            })
            .collect::<BTreeSet<_>>()
    };
    let expected = golden();
    assert_eq!(triples(&graph), triples(&expected));
    assert_same_rows(&graph["links"], &expected["links"], &EDGE_FIELDS);
}

#[test]
fn enums_extensions_initializers_and_imports() {
    let corpus = Corpus::empty("cases");
    fs::write(
        corpus.0.join("Types.swift"),
        "protocol P {\n    func run() -> Int\n    init(x: Int)\n}\nclass C: P {\n    init(x: Int) {}\n    deinit {}\n    subscript(i: Int) -> Int { 0 }\n    func run() -> Int { helper(1) }\n}\nenum E {\n    case a\n    case b(Int)\n}\nfunc helper(_ v: Int) -> Int { v }\n",
    )
    .unwrap();
    fs::write(
        corpus.0.join("More.swift"),
        "import CoreKit\nextension C {\n    func extra() { helper(2) }\n}\n",
    )
    .unwrap();
    let extracted = corpus.extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    let labels: HashSet<&str> = extracted
        .graph
        .nodes
        .iter()
        .map(|node| node.label.as_str())
        .collect();
    for label in [
        ".init()",
        ".deinit()",
        ".subscript()",
        ".extra()",
        "a",
        "b",
        "CoreKit",
    ] {
        assert!(labels.contains(label), "missing {label}");
    }
    assert!(
        extracted
            .graph
            .links
            .iter()
            .any(|edge| edge.relation == "case_of")
    );
    assert!(
        extracted
            .graph
            .links
            .iter()
            .any(|edge| edge.relation == "imports")
    );
    assert!(
        extracted
            .graph
            .nodes
            .iter()
            .any(|node| { node.label == "C" && node.source_file == "Types.swift" })
    );
    assert!(
        !extracted
            .graph
            .nodes
            .iter()
            .any(|node| { node.label == "C" && node.source_file == "More.swift" })
    );
    assert!(extracted.graph.links.iter().any(|edge| {
        edge.relation == "method"
            && extracted
                .graph
                .nodes
                .iter()
                .any(|node| node.id == edge.target && node.label == ".extra()")
    }));
}
