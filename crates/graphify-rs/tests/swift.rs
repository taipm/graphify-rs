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
    let node_diffs = json_diffs(&golden["nodes"], &ours["nodes"]);
    let edge_diffs = json_diffs(&golden["links"], &ours["links"]);
    let _ = fs::remove_dir_all(&root);
    assert!(
        node_diffs.is_empty() && edge_diffs.is_empty() && extracted.warnings.is_empty(),
        "node diffs {node_diffs:?}\nedge diffs {edge_diffs:?}\nwarnings {:?}",
        extracted.warnings
    );
}

fn json_diffs(golden: &Value, ours: &Value) -> Vec<String> {
    let records = |value: &Value| {
        let mut rows: Vec<String> = value
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                let mut item = item.clone();
                if let Some(object) = item.as_object_mut() {
                    object.remove("community");
                }
                item.to_string()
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
