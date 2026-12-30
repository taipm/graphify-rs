use std::path::{Path, PathBuf};
use std::time::Instant;
use std::{env, fs, process};

use graphify_rs::discover::discover;
use graphify_rs::extract_graph;
use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!(
        "graphify-rs-ts-rules-{name}-{}-{}",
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
    let extracted = extract_graph(root, &discover(root).files);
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
fn returned_object_methods_belong_to_the_factory() {
    let root = scratch("factory");
    put(
        &root,
        "src/http.ts",
        "export function createApi() {\n  return {\n    login() { return 1 },\n    forUser() { return this.login() },\n  }\n}\n",
    );
    let graph = graph(&root);
    let login = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == ".login()")
        .map(|node| node["id"].as_str().unwrap().to_owned());
    let for_user = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == ".forUser()")
        .map(|node| node["id"].as_str().unwrap().to_owned());
    let login = login.expect("returned login method");
    let for_user = for_user.expect("returned forUser method");
    assert!(has_edge(
        &graph,
        "src_http_createapi",
        "method",
        &login,
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "src_http_createapi",
        "method",
        &for_user,
        "EXTRACTED"
    ));
    assert!(has_edge(&graph, &for_user, "calls", &login, "EXTRACTED"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn barrel_alias_follows_the_defining_export() {
    let root = scratch("barrel");
    put(
        &root,
        "src/failure.ts",
        "export class RequestError extends Error {}\n",
    );
    put(
        &root,
        "src/index.ts",
        "export { RequestError as HttpError } from './failure'\n",
    );
    put(
        &root,
        "src/app.ts",
        "import { HttpError } from './index'\nexport function boom() { return new HttpError('x') }\n",
    );
    let graph = graph(&root);
    assert!(has_node(&graph, "src_failure_requesterror"));
    assert!(!has_node(&graph, "src_index_httperror"));
    assert!(has_edge(
        &graph,
        "src_app",
        "imports",
        "src_failure_requesterror",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn side_effect_css_import_uses_a_stylesheet_reference() {
    let root = scratch("css");
    put(&root, "src/x.css", ".a { color: red }\n");
    put(
        &root,
        "src/app.ts",
        "import './x.css'\nexport function paint() { return 1 }\n",
    );
    let graph = graph(&root);
    let node = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "ref:stylesheet:src/x.css")
        .expect("stylesheet reference");
    assert_eq!(node["label"], "ref:stylesheet:src/x.css");
    assert_eq!(node["external"], true);
    assert_eq!(node["file_type"], "concept");
    assert!(has_edge(
        &graph,
        "src_app",
        "imports_from",
        "ref:stylesheet:src/x.css",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn cross_file_call_through_a_typed_field_is_inferred() {
    let root = scratch("chain");
    put(
        &root,
        "src/store.ts",
        "export class Store {\n  adopt() { return 1 }\n}\n",
    );
    put(
        &root,
        "src/client.ts",
        "import { Store } from './store'\nexport class Client {\n  store: Store\n  constructor(store: Store) { this.store = store }\n  run() { return this.store.adopt() }\n}\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "src_client_client_run",
        "calls",
        "src_store_store_adopt",
        "INFERRED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn jsx_component_calls_an_imported_helper_and_skips_a_global_tag() {
    let root = scratch("jsx");
    put(
        &root,
        "src/help.ts",
        "export function helper() { return 1 }\n",
    );
    put(
        &root,
        "src/screen.tsx",
        "import { helper } from './help'\nfunction View() { return <i /> }\nexport function Screen() {\n  helper()\n  return <View />\n}\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "src_screen_screen",
        "calls",
        "src_help_helper",
        "EXTRACTED"
    ));
    assert!(!has_edge(
        &graph,
        "src_screen_screen",
        "calls",
        "src_screen_view",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn destructured_require_binds_the_exported_name() {
    let root = scratch("require");
    put(
        &root,
        "src/suite.js",
        "function Suite() {}\nmodule.exports = { Suite }\n",
    );
    put(
        &root,
        "src/index.js",
        "const { Suite: SuiteAlias } = require('./suite')\nfunction run() { return new SuiteAlias() }\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "src_index",
        "imports",
        "src_suite_suite",
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "src_index_run",
        "calls",
        "src_suite_suite",
        "EXTRACTED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn imported_binding_reexported_as_a_const_emits_re_exports() {
    let root = scratch("const-reexport");
    put(&root, "a.ts", "export function foo() { return 1 }\n");
    put(
        &root,
        "index.ts",
        "import { foo } from './a'\nexport const Foo = foo\n",
    );
    let graph = graph(&root);
    assert!(has_edge(&graph, "index", "re_exports", "a", "EXTRACTED"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn member_and_object_const_exports_do_not_invent_re_exports() {
    let root = scratch("const-variants");
    put(
        &root,
        "a.ts",
        "export const imported = { member() { return 1 } }\nexport function left() { return 1 }\nexport function right() { return 2 }\n",
    );
    put(
        &root,
        "index.ts",
        "import { imported, left, right } from './a'\nexport const picked = imported.member\nexport const api = { left, right }\n",
    );
    let graph = graph(&root);
    assert!(!has_edge(&graph, "index", "re_exports", "a", "EXTRACTED"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn nested_function_call_is_direct_and_suppresses_the_callback_ref() {
    let root = scratch("nested-call");
    put(
        &root,
        "utils.ts",
        "export function abort(signal: { addEventListener(name: string, fn: () => void): void }) {\n  trigger()\n  signal.addEventListener('abort', trigger)\n  function trigger() { return 1 }\n}\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "utils_abort",
        "calls",
        "utils_abort_trigger",
        "EXTRACTED"
    ));
    assert!(!has_edge(
        &graph,
        "utils_abort",
        "indirect_call",
        "utils_abort_trigger",
        "INFERRED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn object_method_callback_refs_match_upstream() {
    let root = scratch("object-method");
    put(
        &root,
        "obs.ts",
        "function pipeReducer(prev: number) { return prev }\nexport function observable() {\n  const self = {\n    subscribe() {\n      function unsubscribe() { return 1 }\n      return { unsubscribe }\n    },\n    pipe(operations: number[]) {\n      return operations.reduce(pipeReducer, 0)\n    },\n  }\n  return self\n}\n",
    );
    let graph = graph(&root);
    assert!(!has_edge(
        &graph,
        "obs_observable",
        "indirect_call",
        "obs_observable_unsubscribe",
        "INFERRED"
    ));
    assert!(!has_edge(
        &graph,
        "obs_observable",
        "indirect_call",
        "obs_pipereducer",
        "INFERRED"
    ));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn callback_argument_is_omitted_when_the_same_function_is_called() {
    let root = scratch("callback-dedup");
    put(
        &root,
        "utils.ts",
        "export function isAsyncIterable(value: unknown) { return false }\n",
    );
    put(
        &root,
        "resp.ts",
        "import { isAsyncIterable } from './utils'\nfunction isDataStream(v: unknown) {\n  if (isAsyncIterable(v)) { return true }\n  return Object.values(v as object).some(isAsyncIterable)\n}\n",
    );
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "resp_isdatastream",
        "calls",
        "utils_isasynciterable",
        "EXTRACTED"
    ));
    assert!(!has_edge(
        &graph,
        "resp_isdatastream",
        "indirect_call",
        "utils_isasynciterable",
        "INFERRED"
    ));
    let _ = fs::remove_dir_all(root);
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

#[test]
fn mixed_language_resolution_stays_within_the_time_bound() {
    let root = scratch("perf");
    let ts_files = 350;
    let rust_files = 700;
    for index in 0..ts_files {
        put(
            &root,
            &format!("ts/f{index}.ts"),
            &format!(
                "import {{ helper }} from './f{}'\nexport function helper() {{ return {index} }}\nexport function run() {{ return helper() }}\n",
                (index + 1) % ts_files
            ),
        );
    }
    for index in 0..rust_files {
        let body = (0..8)
            .map(|item| format!("pub fn f{index}_{item}() -> i32 {{ {item} }}"))
            .collect::<Vec<_>>()
            .join("\n");
        put(&root, &format!("rs/m{index}.rs"), &format!("{body}\n"));
    }
    let started = Instant::now();
    let extracted = extract_graph(&root, &discover(&root).files);
    let elapsed = started.elapsed();
    assert!(
        extracted.graph.nodes.len() > rust_files,
        "mixed fixture produced too few nodes"
    );
    assert!(
        elapsed.as_secs_f64() < 5.0,
        "mixed extraction took {:.3}s",
        elapsed.as_secs_f64()
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn doubling_a_mixed_corpus_grows_time_subquadratically() {
    let small = mixed_corpus("scale-small", 400, 80);
    let large = mixed_corpus("scale-large", 800, 160);
    let small_time = extract_seconds(&small);
    let large_time = extract_seconds(&large);
    let _ = fs::remove_dir_all(&small);
    let _ = fs::remove_dir_all(&large);
    assert!(
        large_time <= small_time * 2.5 + 0.05,
        "doubling grew from {small_time:.3}s to {large_time:.3}s"
    );
}

fn mixed_corpus(name: &str, rust_files: usize, ts_files: usize) -> PathBuf {
    let root = scratch(name);
    for index in 0..rust_files {
        put(
            &root,
            &format!("rs/m{index}.rs"),
            &format!("pub fn f{index}() -> i32 {{ {index} }}\n"),
        );
    }
    for index in 0..ts_files {
        put(
            &root,
            &format!("ts/f{index}.ts"),
            &format!(
                "export class Box{index} {{ value() {{ return {index} }} }}\nexport function run{index}(box: Box{index}) {{ return box.value() }}\n"
            ),
        );
    }
    root
}

fn extract_seconds(root: &Path) -> f64 {
    let started = Instant::now();
    let extracted = extract_graph(root, &discover(root).files);
    assert!(!extracted.graph.nodes.is_empty());
    started.elapsed().as_secs_f64()
}

#[test]
fn large_mixed_corpus_stays_within_the_time_bound() {
    let root = scratch("perf-large");
    let rust_files = 2500;
    let ts_files = 650;
    for index in 0..rust_files {
        let body = (0..16)
            .map(|item| format!("pub fn f{index}_{item}() -> i32 {{ {item} }}"))
            .collect::<Vec<_>>()
            .join("\n");
        put(&root, &format!("rs/m{index}.rs"), &format!("{body}\n"));
    }
    for index in 0..ts_files {
        put(
            &root,
            &format!("ts/f{index}.ts"),
            &format!(
                "export function helper{index}() {{ return {index} }}\nexport class Box{index} {{ value() {{ return helper{index}() }} }}\n"
            ),
        );
    }
    for barrel in (0..ts_files).step_by(10) {
        let exports = (barrel..(barrel + 10).min(ts_files))
            .map(|index| format!("export {{ helper{index} }} from './f{index}'"))
            .collect::<Vec<_>>()
            .join("\n");
        put(
            &root,
            &format!("ts/barrel{barrel}.ts"),
            &format!("{exports}\nexport * from './f{barrel}'\n"),
        );
    }
    for index in 0..ts_files {
        let barrel = (index / 10) * 10;
        put(
            &root,
            &format!("ts/use{index}.ts"),
            &format!(
                "import {{ helper{barrel} }} from './barrel{barrel}'\nexport function run{index}() {{ return helper{barrel}() }}\n"
            ),
        );
    }
    let started = Instant::now();
    let extracted = extract_graph(&root, &discover(&root).files);
    let elapsed = started.elapsed();
    assert!(
        extracted.graph.nodes.len() > rust_files * 8,
        "large mixed fixture produced too few nodes"
    );
    let bound = if cfg!(debug_assertions) { 20.0 } else { 5.0 };
    assert!(
        elapsed.as_secs_f64() < bound,
        "large mixed extraction took {:.3}s",
        elapsed.as_secs_f64()
    );
    let _ = fs::remove_dir_all(root);
}
