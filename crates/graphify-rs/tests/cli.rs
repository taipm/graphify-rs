use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::{fs, process};

use serde_json::{Value, json};

fn graphify(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args(args)
        .output()
        .unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn assert_usage_error(args: &[&str]) {
    let output = graphify(args);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success(), "args {args:?} succeeded");
    assert!(
        stderr.contains("usage: graphify-rs <extract|update> <dir>"),
        "args {args:?}: {stderr}"
    );
}

#[test]
fn extract_writes_empty_graph() {
    let dir = scratch("extract");
    let output = graphify(&["extract", dir.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");

    let text = fs::read_to_string(dir.join("graphify-out/graph.json")).unwrap();
    let graph: Value = serde_json::from_str(&text).unwrap();
    let expected = json!({
        "directed": false,
        "multigraph": false,
        "graph": {"schema_version": 1, "graphify_version": "0.9.137"},
        "nodes": [],
        "links": [],
        "hyperedges": []
    });
    assert_eq!(graph, expected);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_arguments_print_usage() {
    for args in [
        &[][..],
        &["extract"],
        &["extract", ".", "extra"],
        &["update"],
        &["unknown", "."],
    ] {
        assert_usage_error(args);
    }
}

#[test]
fn missing_directory_is_rejected_and_not_created() {
    let parent = scratch("missing");
    let missing = parent.join("absent");
    assert_usage_error(&["extract", missing.to_str().unwrap()]);
    assert!(!missing.exists());
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn symlinked_output_is_rejected() {
    let parent = scratch("symlink");
    let victim_dir = parent.join("victim");
    let victim = victim_dir.join("graph.json");
    fs::create_dir_all(&victim_dir).unwrap();
    fs::write(&victim, "keep").unwrap();

    let linked_dir = parent.join("linked-dir");
    fs::create_dir_all(&linked_dir).unwrap();
    symlink(&victim_dir, linked_dir.join("graphify-out")).unwrap();

    let linked_file = parent.join("linked-file");
    fs::create_dir_all(linked_file.join("graphify-out")).unwrap();
    symlink(&victim, linked_file.join("graphify-out/graph.json")).unwrap();

    for root in [linked_dir, linked_file] {
        let output = graphify(&["extract", root.to_str().unwrap()]);
        assert!(!output.status.success(), "{} succeeded", root.display());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
    }
    fs::remove_dir_all(parent).unwrap();
}
