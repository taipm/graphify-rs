use std::collections::BTreeSet;
use std::path::Path;
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::extract_graph;
use serde_json::Value;

#[test]
fn alias_default_and_tsx_fixture_matches_upstream_graph() {
    let root = env::temp_dir().join(format!("graphify-rs-ts-rich-{}", process::id()));
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/typescript");
    copy_tree(&fixture, &root);
    let extracted = extract_graph(&root, &discover(&root).files);
    let ours = serde_json::to_value(&extracted.graph).unwrap();
    let golden: Value =
        serde_json::from_str(include_str!("fixtures/typescript/graph.golden.json")).unwrap();
    let missing_nodes = diff(&ids(&golden["nodes"]), &ids(&ours["nodes"]));
    let extra_nodes = diff(&ids(&ours["nodes"]), &ids(&golden["nodes"]));
    let missing_edges = diff(&edges(&golden["links"]), &edges(&ours["links"]));
    let extra_edges = diff(&edges(&ours["links"]), &edges(&golden["links"]));
    let _ = fs::remove_dir_all(&root);
    assert!(
        missing_nodes.is_empty()
            && extra_nodes.is_empty()
            && missing_edges.is_empty()
            && extra_edges.is_empty(),
        "missing nodes {missing_nodes:?}\nextra nodes {extra_nodes:?}\nmissing edges {missing_edges:?}\nextra edges {extra_edges:?}\nwarnings {:?}",
        extracted.warnings
    );
}

#[test]
fn kit_fixture_matches_upstream_graph() {
    let root = env::temp_dir().join(format!("graphify-rs-ts-{}", process::id()));
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ts");
    copy_tree(&fixture, &root);
    let extracted = extract_graph(&root, &discover(&root).files);
    let ours = serde_json::to_value(&extracted.graph).unwrap();
    let golden: Value =
        serde_json::from_str(include_str!("fixtures/ts/graph.golden.json")).unwrap();
    let missing_nodes = diff(&ids(&golden["nodes"]), &ids(&ours["nodes"]));
    let extra_nodes = diff(&ids(&ours["nodes"]), &ids(&golden["nodes"]));
    let missing_edges = diff(&edges(&golden["links"]), &edges(&ours["links"]));
    let extra_edges = diff(&edges(&ours["links"]), &edges(&golden["links"]));
    let _ = fs::remove_dir_all(&root);
    assert!(
        missing_nodes.is_empty()
            && extra_nodes.is_empty()
            && missing_edges.is_empty()
            && extra_edges.is_empty(),
        "missing nodes {missing_nodes:?}\nextra nodes {extra_nodes:?}\nmissing edges {missing_edges:?}\nextra edges {extra_edges:?}\nwarnings {:?}",
        extracted.warnings
    );
}

fn ids(nodes: &Value) -> BTreeSet<String> {
    nodes
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap().to_owned())
        .collect()
}

fn edges(links: &Value) -> BTreeSet<String> {
    links
        .as_array()
        .unwrap()
        .iter()
        .map(|edge| {
            format!(
                "{} {} {} {}",
                edge["source"].as_str().unwrap(),
                edge["target"].as_str().unwrap(),
                edge["relation"].as_str().unwrap(),
                edge["confidence"].as_str().unwrap()
            )
        })
        .collect()
}

fn diff(left: &BTreeSet<String>, right: &BTreeSet<String>) -> Vec<String> {
    left.difference(right).cloned().collect()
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
