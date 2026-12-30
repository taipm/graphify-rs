use std::path::Path;
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::extract_graph;
use serde_json::Value;

#[test]
fn kit_fixture_matches_upstream_graph() {
    let root = env::temp_dir().join(format!("graphify-rs-swift-{}", process::id()));
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/swift");
    copy_tree(&fixture, &root);
    let extracted = extract_graph(&root, &discover(&root).files);
    let ours = serde_json::to_value(&extracted.graph).unwrap();
    let golden: Value =
        serde_json::from_str(include_str!("fixtures/swift/graph.golden.json")).unwrap();
    let node_diffs = field_diffs(&golden["nodes"], &ours["nodes"], &NODE_FIELDS);
    let edge_diffs = field_diffs(&golden["links"], &ours["links"], &EDGE_FIELDS);
    let _ = fs::remove_dir_all(&root);
    assert!(
        node_diffs.is_empty() && edge_diffs.is_empty() && extracted.warnings.is_empty(),
        "node diffs {node_diffs:?}\nedge diffs {edge_diffs:?}\nwarnings {:?}",
        extracted.warnings
    );
}

const NODE_FIELDS: [&str; 6] = [
    "id",
    "label",
    "source_file",
    "source_location",
    "file_type",
    "metadata",
];
const EDGE_FIELDS: [&str; 8] = [
    "source",
    "target",
    "relation",
    "confidence",
    "confidence_score",
    "context",
    "source_file",
    "source_location",
];

fn field_diffs(golden: &Value, ours: &Value, fields: &[&str]) -> Vec<String> {
    let records = |value: &Value| {
        let mut rows: Vec<String> = value
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                fields
                    .iter()
                    .map(|field| format!("{field}={}", item.get(*field).unwrap_or(&Value::Null)))
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect();
        rows.sort();
        rows
    };
    let left = records(golden);
    let right = records(ours);
    left.iter()
        .filter(|row| !right.contains(row))
        .chain(right.iter().filter(|row| !left.contains(row)))
        .cloned()
        .collect()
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
