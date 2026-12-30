use std::path::Path;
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
        let node_diffs = field_diffs(&golden["nodes"], &ours["nodes"], &NODE_FIELDS);
        let edge_diffs = field_diffs(&golden["links"], &ours["links"], &EDGE_FIELDS);
        let _ = fs::remove_dir_all(&scratch);
        if !node_diffs.is_empty() || !edge_diffs.is_empty() || !extracted.warnings.is_empty() {
            failures.push(format!(
                "{} node diffs {node_diffs:?} edge diffs {edge_diffs:?} warnings {:?}",
                name.to_string_lossy(),
                extracted.warnings
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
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
