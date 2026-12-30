use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use serde_json::{Map, Value};

const NODE_FIELDS: [&str; 8] = [
    "id",
    "label",
    "file_type",
    "source_file",
    "source_location",
    "type",
    "ecosystem",
    "version",
];
const EDGE_FIELDS: [&str; 9] = [
    "source",
    "target",
    "relation",
    "context",
    "confidence",
    "confidence_score",
    "source_file",
    "source_location",
    "weight",
];

fn scratch(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!("graphify-rs-{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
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

fn fixture_root(name: &str) -> PathBuf {
    let root = scratch(name);
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cargo_workspace"),
        &root,
    );
    root
}

fn extract(root: &Path) -> Value {
    let extracted = graphify_rs::extract_graph(root, &discover(root).files);
    assert_eq!(extracted.warnings, Vec::<String>::new());
    serde_json::to_value(extracted.graph).unwrap()
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/cargo_workspace_golden.json")).unwrap()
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

fn graphify(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args(args)
        .output()
        .unwrap()
}

fn explain(graph: &Path, query: &str) -> Option<Output> {
    let candidates = [
        env::var_os("GRAPHIFY_BIN").map(PathBuf::from),
        Some(PathBuf::from("graphify")),
    ];
    for candidate in candidates.into_iter().flatten() {
        let output = Command::new(&candidate)
            .args(["explain", query, "--graph"])
            .arg(graph)
            .output();
        if let Ok(output) = output {
            return Some(output);
        }
    }
    None
}

#[test]
fn cargo_workspace_matches_python_graphify() {
    let root = fixture_root("cargo-golden");
    let graph = extract(&root);
    let python = golden();
    assert_eq!(
        rows(&graph["nodes"], &NODE_FIELDS),
        rows(&python["nodes"], &NODE_FIELDS)
    );
    assert_eq!(
        rows(&graph["links"], &EDGE_FIELDS),
        rows(&python["links"], &EDGE_FIELDS)
    );
    let pkg_nodes = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["id"].as_str().is_some_and(|id| id.starts_with("pkg_")))
        .count();
    let depends_on = graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edge| edge["relation"] == "depends_on")
        .count();
    assert_eq!(pkg_nodes, 2);
    assert_eq!(depends_on, 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn explain_pkg_nodes_exit_zero() {
    let root = fixture_root("cargo-explain");
    let out = root.join("graphify-out");
    let output = graphify(&[
        "extract",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let graph_path = out.join("graph.json");
    let graph: Value = serde_json::from_slice(&fs::read(&graph_path).unwrap()).unwrap();
    for query in ["pkg_app", "pkg_core_types"] {
        assert!(
            graph["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["id"] == query),
            "missing {query}"
        );
        if let Some(explained) = explain(&graph_path, query) {
            let stderr = String::from_utf8_lossy(&explained.stderr);
            let stdout = String::from_utf8_lossy(&explained.stdout);
            assert!(
                explained.status.success(),
                "explain {query} exited {:?}: {stdout}{stderr}",
                explained.status.code()
            );
            assert_eq!(explained.status.code(), Some(0));
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn phase_timing_reports_extract_and_resolve_totals() {
    let root = fixture_root("cargo-phase");
    let out = root.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args([
            "extract",
            root.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ])
        .env("GRAPHIFY_PHASE", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    let extract = stderr
        .lines()
        .find(|line| line.starts_with("extract "))
        .unwrap_or_else(|| panic!("missing extract total in {stderr}"));
    let resolve = stderr
        .lines()
        .find(|line| line.starts_with("resolve "))
        .unwrap_or_else(|| panic!("missing resolve total in {stderr}"));
    assert!(extract.split_whitespace().nth(1).is_some(), "{extract}");
    assert!(resolve.split_whitespace().nth(1).is_some(), "{resolve}");
    fs::remove_dir_all(root).unwrap();
}
