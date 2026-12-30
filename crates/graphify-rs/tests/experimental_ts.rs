use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{fs, process};

use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn put(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn graphify(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args(args)
        .env_remove("GRAPHIFY_RS_EXPERIMENTAL_TS")
        .output()
        .unwrap()
}

fn graphify_env(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args(args)
        .env("GRAPHIFY_RS_EXPERIMENTAL_TS", "1")
        .output()
        .unwrap()
}

fn mixed(root: &Path) {
    put(root, "src/lib.rs", "pub fn rust_only() -> i32 { 1 }\n");
    put(
        root,
        "web/app.ts",
        "export function tsOnly() { return 1 }\n",
    );
    put(
        root,
        "web/app.js",
        "export function jsOnly() { return 2 }\n",
    );
    put(root, "package.json", "{\"name\":\"mixed\"}\n");
    put(root, "tsconfig.json", "{\"compilerOptions\":{}}\n");
}

fn graph_bytes(root: &Path) -> Vec<u8> {
    fs::read(root.join("graphify-out/graph.json")).unwrap()
}

fn graph_json(root: &Path) -> Value {
    serde_json::from_slice(&graph_bytes(root)).unwrap()
}

#[test]
fn flag_off_mixed_fixture_matches_a_tree_without_typescript_files() {
    let mixed_root = scratch("mixed-off");
    mixed(&mixed_root);
    let output = graphify(&["extract", mixed_root.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let mixed_graph = graph_json(&mixed_root);
    let nodes = mixed_graph["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().all(|node| {
            let file = node["source_file"].as_str().unwrap_or("");
            !file.ends_with(".ts")
                && !file.ends_with(".js")
                && file != "package.json"
                && file != "tsconfig.json"
        }),
        "{nodes:?}"
    );

    let rust_root = scratch("mixed-rust");
    put(
        &rust_root,
        "src/lib.rs",
        "pub fn rust_only() -> i32 { 1 }\n",
    );
    let output = graphify(&["extract", rust_root.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(graph_bytes(&mixed_root), graph_bytes(&rust_root));

    let _ = fs::remove_dir_all(mixed_root);
    let _ = fs::remove_dir_all(rust_root);
}

#[test]
fn flag_on_extracts_typescript_nodes() {
    let root = scratch("mixed-on");
    mixed(&root);
    let output = graphify(&["extract", root.to_str().unwrap(), "--experimental-ts"]);
    assert!(output.status.success(), "{output:?}");
    let graph = graph_json(&root);
    let labels: Vec<&str> = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| node["label"].as_str())
        .collect();
    assert!(
        labels.iter().any(|label| label.contains("tsOnly")),
        "{labels:?}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn env_flag_extracts_typescript_nodes() {
    let root = scratch("mixed-env");
    mixed(&root);
    let output = graphify_env(&["extract", root.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let graph = graph_json(&root);
    assert!(graph["nodes"].as_array().unwrap().iter().any(|node| {
        node["label"]
            .as_str()
            .is_some_and(|label| label.contains("tsOnly"))
    }));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn update_after_switching_the_flag_drops_typescript_nodes() {
    let root = scratch("mixed-switch");
    mixed(&root);
    let on = graphify(&["extract", root.to_str().unwrap(), "--experimental-ts"]);
    assert!(on.status.success(), "{on:?}");
    assert!(
        graph_json(&root)["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["source_file"] == "web/app.ts")
    );

    let off = graphify(&["update", root.to_str().unwrap()]);
    assert!(off.status.success(), "{off:?}");
    let graph = graph_json(&root);
    assert!(
        graph["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|node| node["source_file"] != "web/app.ts" && node["source_file"] != "web/app.js")
    );

    let fresh = scratch("mixed-switch-fresh");
    put(&fresh, "src/lib.rs", "pub fn rust_only() -> i32 { 1 }\n");
    let output = graphify(&["extract", fresh.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(graph_bytes(&root), graph_bytes(&fresh));

    let again = graphify(&["update", root.to_str().unwrap(), "--experimental-ts"]);
    assert!(again.status.success(), "{again:?}");
    assert!(
        graph_json(&root)["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["source_file"] == "web/app.ts")
    );

    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(fresh);
}
