use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::{Extracted, extract_graph};
use serde_json::Value;

struct Corpus(PathBuf);

impl Corpus {
    fn empty(name: &str) -> Self {
        let root = env::temp_dir().join(format!("graphify-rs-ts-{name}-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn fixture(name: &str, folder: &str) -> Self {
        let corpus = Self::empty(name);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(folder);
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
        } else if entry.file_name() != "graph.golden.json" {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn node_key(node: &Value) -> String {
    format!(
        "{}|{}|{}|{}",
        node["id"].as_str().unwrap_or(""),
        node["label"].as_str().unwrap_or(""),
        node["source_file"].as_str().unwrap_or(""),
        node["source_location"].as_str().unwrap_or(""),
    )
}

fn edge_key(edge: &Value) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        edge["source"].as_str().unwrap_or(""),
        edge["target"].as_str().unwrap_or(""),
        edge["relation"].as_str().unwrap_or(""),
        edge["confidence"].as_str().unwrap_or(""),
        edge["context"].as_str().unwrap_or(""),
    )
}

fn keys(items: &Value, key: fn(&Value) -> String) -> BTreeSet<String> {
    items.as_array().unwrap().iter().map(key).collect()
}

fn assert_same(ours: &Value, golden: &Value, field: &str, key: fn(&Value) -> String) {
    let (ours, golden) = (keys(&ours[field], key), keys(&golden[field], key));
    let missing: Vec<&String> = golden.difference(&ours).collect();
    let extra: Vec<&String> = ours.difference(&golden).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{field} missing: {missing:#?}\nextra: {extra:#?}"
    );
}

fn compare_fixture(name: &str, folder: &str, golden: &str) {
    let extracted = Corpus::fixture(name, folder).extract();
    assert_eq!(extracted.warnings, Vec::<String>::new());
    let graph = serde_json::to_value(extracted.graph).unwrap();
    let golden: Value = serde_json::from_str(golden).unwrap();
    assert_same(&graph, &golden, "nodes", node_key);
    assert_same(&graph, &golden, "links", edge_key);
}

#[test]
fn kit_fixture_matches_python_graphify() {
    compare_fixture("kit", "ts", include_str!("fixtures/ts/graph.golden.json"));
}

#[test]
fn rich_fixture_matches_python_graphify() {
    compare_fixture(
        "rich",
        "typescript",
        include_str!("fixtures/typescript/graph.golden.json"),
    );
}
