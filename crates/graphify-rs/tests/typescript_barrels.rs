use graphify_rs::discover::discover_with;
use graphify_rs::extract_graph;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

fn scratch(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!(
        "graphify-rs-ts-barrels-{name}-{}-{}",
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

fn has_edge(graph: &Value, source: &str, relation: &str, target: &str, confidence: &str) -> bool {
    graph["links"].as_array().unwrap().iter().any(|edge| {
        edge["source"] == source
            && edge["relation"] == relation
            && edge["target"] == target
            && edge["confidence"] == confidence
    })
}

#[test]
fn renamed_barrel_export_resolves_the_call() {
    let root = scratch("rename-call");
    put(&root, "x.ts", "export function original() { return 1 }\n");
    put(
        &root,
        "index.ts",
        "export function local() { return 2 }\nexport { original as renamed } from './x'\n",
    );
    put(
        &root,
        "app.ts",
        "import { renamed } from './index'\nexport function run() { return renamed() }\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "app_run",
        "calls",
        "x_original",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn local_reexport_of_an_import_keeps_the_symbol_edge() {
    let root = scratch("local-reexport");
    put(
        &root,
        "fake-desktop.ts",
        "export class FakeDesktop { open() { return 1 } }\n",
    );
    put(
        &root,
        "index.ts",
        "import { FakeDesktop } from './fake-desktop'\nexport function local() { return 0 }\nexport { FakeDesktop }\n",
    );
    put(
        &root,
        "app.ts",
        "import { FakeDesktop } from './index'\nexport function run() { return new FakeDesktop().open() }\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "index",
        "re_exports",
        "fake_desktop",
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "app",
        "imports",
        "fake_desktop_fakedesktop",
        "EXTRACTED"
    ));
    assert!(!has_node(&graph, "index_fakedesktop"));
    assert!(has_edge(
        &graph,
        "app_run",
        "calls",
        "fake_desktop_fakedesktop_open",
        "INFERRED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn star_and_line_barrel_reexports_bind_through_local_symbols() {
    let root = scratch("star-line");
    put(
        &root,
        "fake-review.ts",
        "export function fakeReview() { return 2 }\n",
    );
    put(
        &root,
        "fake-desktop.ts",
        "export class FakeDesktop { open() { return 1 } }\n",
    );
    put(
        &root,
        "index.ts",
        "export function local() { return 0 }\nexport * from './fake-review'\n",
    );
    let mut conversations = String::from("export function local() { return 0 }\n");
    for index in 0..63 {
        conversations.push_str(&format!("const pad{index} = {index}\n"));
    }
    conversations.push_str("export { FakeDesktop } from './fake-desktop'\n");
    put(&root, "conversations.ts", &conversations);
    put(
        &root,
        "app.ts",
        "import { fakeReview } from './index'\nimport { FakeDesktop } from './conversations'\nexport function run() { return fakeReview() + new FakeDesktop().open() }\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "index",
        "re_exports",
        "fake_review",
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "conversations",
        "re_exports",
        "fake_desktop_fakedesktop",
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "app_run",
        "calls",
        "fake_review_fakereview",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn type_only_barrel_reexport_keeps_the_type_edge() {
    let root = scratch("type-barrel");
    put(
        &root,
        "x.ts",
        "export type Item = { n: number }\nexport function value() { return 1 }\n",
    );
    put(
        &root,
        "index.ts",
        "export function local() { return 2 }\nexport type { Item } from './x'\n",
    );
    put(
        &root,
        "app.ts",
        "import type { Item } from './index'\nexport function run(item: Item) { return item.n }\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "index",
        "re_exports",
        "x_item",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}
