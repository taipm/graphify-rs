use graphify_rs::discover::discover_with;
use graphify_rs::extract_graph;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

fn scratch(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = env::temp_dir().join(format!(
        "graphify-rs-ts-followups-{name}-{}-{}",
        process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root)?;
    Ok(root)
}

fn put(root: &Path, path: &str, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    let path = root.join(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn graph(root: &Path) -> Value {
    graphify_rs::set_experimental_ts(true);
    let extracted = extract_graph(root, &discover_with(root, true).files);
    serde_json::to_value(extracted.graph).expect("graph json")
}

fn has_edge(graph: &Value, source: &str, relation: &str, target: &str, confidence: &str) -> bool {
    graph["links"].as_array().is_some_and(|links| {
        links.iter().any(|edge| {
            edge["source"] == source
                && edge["relation"] == relation
                && edge["target"] == target
                && edge["confidence"] == confidence
        })
    })
}

#[test]
fn field_initialized_with_new_resolves_the_method_call() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("field-new")?;
    put(
        &root,
        "emitter.ts",
        "export class Emitter {\n  once() { return 1; }\n}\n",
    )?;
    put(
        &root,
        "app.ts",
        "import { Emitter } from \"./emitter\";\nexport class App {\n  emitter = new Emitter();\n  run() {\n    this.emitter.once();\n  }\n}\n",
    )?;
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "app_app_run",
        "calls",
        "emitter_emitter_once",
        "INFERRED"
    ));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn interface_property_path_resolves_the_method_call() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("property-path")?;
    put(
        &root,
        "iface.ts",
        "interface Box { open(): number }\ninterface Store { box: Box }\nexport function use(store: Store) {\n  return store.box.open();\n}\n",
    )?;
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "iface_use",
        "calls",
        "iface_box_open",
        "INFERRED"
    ));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn module_level_callback_arguments_emit_indirect_calls() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("module-args")?;
    put(
        &root,
        "memo.ts",
        "function areEqual() { return true; }\nfunction Canvas() { return null; }\nfunction memo(view: unknown, equal: unknown) { return view; }\nexport const View = memo(Canvas, areEqual);\n",
    )?;
    let graph = graph(&root);
    assert!(has_edge(
        &graph,
        "memo",
        "indirect_call",
        "memo_canvas",
        "INFERRED"
    ));
    assert!(has_edge(
        &graph,
        "memo",
        "indirect_call",
        "memo_areequal",
        "INFERRED"
    ));
    fs::remove_dir_all(root)?;
    Ok(())
}
