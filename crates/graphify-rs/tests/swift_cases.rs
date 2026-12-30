use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::extract_graph;
use serde_json::Value;

#[test]
fn category_fixtures_match_upstream_graphs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/swift-cases");
    let mut failures = Vec::new();
    for entry in fs::read_dir(&root).unwrap() {
        let entry = entry.unwrap();
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        let name = entry.file_name();
        let case = root.join(&name);
        let scratch = env::temp_dir().join(format!(
            "graphify-rs-swift-case-{}-{}",
            process::id(),
            name.to_string_lossy()
        ));
        copy_tree(&case, &scratch);
        let extracted = extract_graph(&scratch, &discover(&scratch).files);
        let ours = serde_json::to_value(&extracted.graph).unwrap();
        let golden: Value =
            serde_json::from_str(&fs::read_to_string(case.join("graph.golden.json")).unwrap())
                .unwrap();
        let missing_nodes = diff(&ids(&golden["nodes"]), &ids(&ours["nodes"]));
        let extra_nodes = diff(&ids(&ours["nodes"]), &ids(&golden["nodes"]));
        let missing_edges = diff(&edges(&golden["links"]), &edges(&ours["links"]));
        let extra_edges = diff(&edges(&ours["links"]), &edges(&golden["links"]));
        let _ = fs::remove_dir_all(&scratch);
        if !(missing_nodes.is_empty()
            && extra_nodes.is_empty()
            && missing_edges.is_empty()
            && extra_edges.is_empty())
        {
            failures.push(format!(
                "{} missing nodes {missing_nodes:?} extra nodes {extra_nodes:?} missing edges {missing_edges:?} extra edges {extra_edges:?}",
                name.to_string_lossy()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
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
        } else if entry.path().extension().and_then(|ext| ext.to_str()) != Some("json") {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[allow(dead_code)]
fn _keep_pathbuf(_: PathBuf) {}
