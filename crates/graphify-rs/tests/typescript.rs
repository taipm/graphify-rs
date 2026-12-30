use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::{Extracted, extract_graph};
use serde_json::{Map, Value};

const NODE_FIELDS: [&str; 6] = [
    "id",
    "label",
    "file_type",
    "source_file",
    "source_location",
    "_callable",
];
const EDGE_FIELDS: [&str; 8] = [
    "source",
    "target",
    "relation",
    "context",
    "confidence",
    "source_file",
    "source_location",
    "weight",
];

struct Corpus(PathBuf);

impl Corpus {
    fn fixture() -> Self {
        Self::named("typescript", "graphify-rs-ts")
    }

    fn named(folder: &str, prefix: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = env::temp_dir().join(format!("{prefix}-{folder}-{}-{nonce}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder);
        copy_tree(&fixture, &root);
        Self(root)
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
        } else if entry.file_name() != "graph.golden.json" {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn rows(items: &Value, fields: &[&str]) -> BTreeSet<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item.get("external").is_none())
        .map(|item| {
            let kept: Map<String, Value> = fields
                .iter()
                .filter_map(|field| Some(((*field).to_owned(), item.get(*field)?.clone())))
                .collect();
            Value::from(kept).to_string()
        })
        .collect()
}

fn assert_same_rows(ours: &Value, python: &Value, fields: &[&str]) {
    let (ours, python) = (rows(ours, fields), rows(python, fields));
    let missing: Vec<&String> = python.difference(&ours).collect();
    let extra: Vec<&String> = ours.difference(&python).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing: {missing:#?}\nextra: {extra:#?}"
    );
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/typescript/graph.golden.json")).unwrap()
}

fn inferred_golden() -> Value {
    serde_json::from_str(include_str!(
        "fixtures/typescript_inferred/graph.golden.json"
    ))
    .unwrap()
}

fn inferred_rows(graph: &Value) -> Value {
    let links: Vec<Value> = graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edge| edge["confidence"] == "INFERRED")
        .cloned()
        .collect();
    Value::Array(links)
}

#[test]
fn fixture_nodes_match_python_graphify() {
    let extracted = Corpus::fixture().extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    let graph = serde_json::to_value(extracted.graph).unwrap();
    assert_same_rows(&graph["nodes"], &golden()["nodes"], &NODE_FIELDS);
}

#[test]
fn fixture_extracted_edges_match_python_graphify() {
    let extracted = Corpus::fixture().extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let extracted_edges = |graph: &Value| {
        let links: Vec<Value> = graph["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edge| edge["confidence"] == "EXTRACTED")
            .cloned()
            .collect();
        Value::Array(links)
    };
    assert_same_rows(
        &extracted_edges(&graph),
        &extracted_edges(&golden()),
        &EDGE_FIELDS,
    );
}

#[test]
fn inferred_edges_match_python_graphify() {
    let extracted = Corpus::named("typescript_inferred", "graphify-rs-ts-inferred").extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    assert_same_rows(
        &inferred_rows(&graph),
        &inferred_rows(&inferred_golden()),
        &EDGE_FIELDS,
    );
}

#[test]
fn typescript_output_satisfies_the_schema() {
    let extracted = Corpus::fixture().extract();
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let nodes = graph["nodes"].as_array().unwrap();
    let links = graph["links"].as_array().unwrap();
    assert!(!nodes.is_empty() && !links.is_empty());
    let ids: HashSet<&str> = nodes
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), nodes.len());
    for node in nodes {
        for field in ["id", "label", "norm_label"] {
            assert!(!node[field].as_str().unwrap().is_empty(), "{field}: {node}");
        }
    }
    for link in links {
        for endpoint in ["source", "target"] {
            assert!(ids.contains(link[endpoint].as_str().unwrap()), "{link}");
        }
    }
}
