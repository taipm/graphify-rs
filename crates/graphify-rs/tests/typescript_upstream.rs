use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover_with;
use graphify_rs::extract_graph;
use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!(
        "graphify-rs-ts-upstream-{name}-{}-{}",
        process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn put(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn graph(root: &Path) -> Value {
    graphify_rs::set_experimental_ts(true);
    let extracted = extract_graph(root, &discover_with(root, true).files);
    serde_json::to_value(extracted.graph).unwrap()
}

fn has_node(graph: &Value, id: &str) -> bool {
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|node| node["id"] == id)
}

fn has_label(graph: &Value, label: &str) -> bool {
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|node| node["label"] == label)
}

fn has_edge(graph: &Value, source: &str, relation: &str, target: &str) -> bool {
    graph["links"].as_array().unwrap().iter().any(|edge| {
        edge["source"] == source && edge["relation"] == relation && edge["target"] == target
    })
}

#[test]
fn nested_function_inside_an_object_method_stays_on_the_factory() {
    let root = scratch("nested");
    put(
        &root,
        "plugin.ts",
        "export function plugin() {\n  const api = {\n    run() {\n      function helper() { return 1 }\n      const local = () => helper()\n      return local()\n    },\n  }\n  return api\n}\n",
    );
    let graph = graph(&root);
    assert!(has_node(&graph, "plugin_plugin_helper"));
    assert!(!has_label(&graph, "local()"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn constructor_assignment_becomes_a_class_method() {
    let root = scratch("assign");
    put(
        &root,
        "overlay.ts",
        "export class Overlay {\n  constructor() {\n    this.closeOnEsc = (event: string) => event\n  }\n}\n",
    );
    let graph = graph(&root);
    assert!(has_node(&graph, "overlay_overlay_closeonesc"));
    assert!(has_edge(
        &graph,
        "overlay_overlay",
        "method",
        "overlay_overlay_closeonesc"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn class_field_object_methods_belong_to_the_class() {
    let root = scratch("field");
    put(
        &root,
        "runner.ts",
        "export class Runner {\n  proxy = {\n    get() { return 1 }\n  }\n}\n",
    );
    let graph = graph(&root);
    assert!(has_node(&graph, "runner_get"));
    assert!(has_edge(&graph, "runner", "contains", "runner_get"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn dynamic_import_emits_a_file_level_edge_and_a_module_node() {
    let root = scratch("dyn");
    put(
        &root,
        "app.ts",
        "export async function load() {\n  return import('postcss')\n}\n",
    );
    let graph = graph(&root);
    assert!(has_node(&graph, "postcss"));
    assert!(has_edge(&graph, "app", "dynamic_import", "postcss"));
    assert!(has_edge(&graph, "app_load", "imports_from", "ref_postcss"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn comment_rfc_citations_become_doc_ref_nodes() {
    let root = scratch("rfc");
    put(
        &root,
        "host.ts",
        "// See RFC 9110 for host checks.\nexport function check() { return 1 }\n",
    );
    let graph = graph(&root);
    assert!(has_node(&graph, "docref_rfc_9110"));
    assert!(has_edge(&graph, "host", "cites", "docref_rfc_9110"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn underscore_function_also_attributes_imported_calls_to_the_plain_id() {
    let root = scratch("under");
    put(
        &root,
        "config.ts",
        "export function resolveConfig() { return 1 }\n",
    );
    put(
        &root,
        "index.ts",
        "import { resolveConfig } from './config'\nexport function createServer() { return _createServer() }\nexport function _createServer() { return resolveConfig() }\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "index_createserver",
        "calls",
        "config_resolveconfig"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn locally_bound_dynamic_import_names_are_not_corpus_calls() {
    let root = scratch("shadow");
    put(
        &root,
        "server.ts",
        "export function createServer() { return 1 }\n",
    );
    put(
        &root,
        "cli.ts",
        "export function boot() {\n  return Promise.resolve().then(async () => {\n    const { createServer } = await import('./server')\n    return createServer()\n  })\n}\n",
    );
    let graph = graph(&root);
    assert!(!has_edge(&graph, "cli", "calls", "server_createserver"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn call_prefers_the_function_over_a_case_colliding_type() {
    let root = scratch("case");
    put(
        &root,
        "utils.ts",
        "type AsyncFlatten = string\nexport function asyncFlatten() { return 1 }\n",
    );
    put(
        &root,
        "app.ts",
        "import { asyncFlatten } from './utils'\nexport function run() { return asyncFlatten() }\n",
    );
    let graph = graph(&root);
    let target = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == "asyncFlatten()")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(has_edge(&graph, "app_run", "calls", &target));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn module_array_pattern_const_is_a_binding_node() {
    let root = scratch("pattern");
    put(
        &root,
        "config.ts",
        "const [major, minor] = process.versions.node.split('.').map(Number)\nexport function version() { return major + minor }\n",
    );
    let graph = graph(&root);
    assert!(has_label(&graph, "[major, minor]"));
    let _ = fs::remove_dir_all(root);
}
