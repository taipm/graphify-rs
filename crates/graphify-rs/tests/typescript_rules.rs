use graphify_rs::discover::discover_with;
use graphify_rs::extract_graph;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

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
        "contains",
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
