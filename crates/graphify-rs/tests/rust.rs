use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::{Extracted, extract_graph};
use serde_json::{Map, Value};

const NODE_FIELDS: [&str; 8] = [
    "id",
    "label",
    "file_type",
    "source_file",
    "source_location",
    "_rust_declaration_count",
    "_rust_impl_key",
    "_rust_ret",
];
const EDGE_FIELDS: [&str; 11] = [
    "source",
    "target",
    "relation",
    "context",
    "confidence",
    "confidence_score",
    "source_file",
    "source_location",
    "weight",
    "also_seen",
    "_rust_use_module_path",
];

struct Corpus(PathBuf);

impl Corpus {
    fn empty(name: &str) -> Self {
        let root = env::temp_dir().join(format!("graphify-rs-{name}-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn fixture(name: &str) -> Self {
        let corpus = Self::empty(name);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust");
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
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture_graph(name: &str) -> Value {
    let extracted = Corpus::fixture(name).extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    serde_json::to_value(extracted.graph).unwrap()
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/rust_golden.json")).unwrap()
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

#[test]
fn nodes_match_python_graphify() {
    let graph = fixture_graph("golden-nodes");
    assert_same_rows(&graph["nodes"], &golden()["nodes"], &NODE_FIELDS);
}

#[test]
fn edges_match_python_graphify() {
    let graph = fixture_graph("golden-edges");
    assert_same_rows(&graph["links"], &golden()["links"], &EDGE_FIELDS);
}

#[test]
fn extracted_graph_satisfies_the_schema() {
    let graph = fixture_graph("schema");
    let nodes = graph["nodes"].as_array().unwrap();
    let links = graph["links"].as_array().unwrap();
    assert!(!nodes.is_empty() && !links.is_empty());

    let ids: HashSet<&str> = nodes
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), nodes.len(), "duplicate node ids");
    for node in nodes {
        for field in ["id", "label", "norm_label"] {
            assert!(!node[field].as_str().unwrap().is_empty(), "{field}: {node}");
        }
        assert!(node["source_file"].is_string(), "{node}");
        assert!(
            ["code", "concept"].contains(&node["file_type"].as_str().unwrap()),
            "{node}"
        );
    }
    for link in links {
        for field in ["relation", "source_file", "source_location"] {
            assert!(!link[field].as_str().unwrap().is_empty(), "{field}: {link}");
        }
        for endpoint in ["source", "target"] {
            assert!(ids.contains(link[endpoint].as_str().unwrap()), "{link}");
        }
        let score = link["confidence_score"].as_f64().unwrap();
        let allowed: &[f64] = match link["confidence"].as_str().unwrap() {
            "EXTRACTED" => &[1.0],
            "INFERRED" => &[0.55, 0.85],
            other => panic!("unexpected confidence {other}: {link}"),
        };
        assert!(allowed.contains(&score), "{link}");
    }
}

#[test]
fn an_impl_for_unit_keeps_the_file_node() {
    let corpus = Corpus::empty("unit-impl");
    fs::write(corpus.0.join("a.rs"), "impl Tr for () { fn f(&self) {} }").unwrap();
    let graph = corpus.extract().graph;
    let file = graph
        .nodes
        .iter()
        .find(|node| node.id.as_ref() == "a")
        .unwrap();
    assert_eq!(file.label.as_ref(), "a.rs");
    assert!(graph.nodes.iter().any(|node| node.label.as_ref() == "()"));
}

#[test]
fn an_unreadable_source_is_reported_and_skipped() {
    let corpus = Corpus::empty("not-utf8");
    fs::write(corpus.0.join("bad.rs"), b"fn caf\xe9() {}").unwrap();
    fs::write(corpus.0.join("good.rs"), "fn ok() {}").unwrap();
    let extracted = corpus.extract();
    assert_eq!(extracted.warnings.len(), 1, "{:?}", extracted.warnings);
    assert!(extracted.warnings[0].starts_with("skipped bad.rs: "));
    let ids: Vec<&str> = extracted
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_ref())
        .collect();
    assert_eq!(ids, ["good", "good_ok"]);
}
