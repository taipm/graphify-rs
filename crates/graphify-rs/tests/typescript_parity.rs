use graphify_rs::discover::discover_with;
use graphify_rs::extract_graph;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

fn scratch(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = env::temp_dir().join(format!(
        "graphify-rs-ts-parity-{name}-{}-{}",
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

fn node_id(graph: &Value, label: &str) -> Option<String> {
    graph["nodes"].as_array()?.iter().find_map(|node| {
        (node["label"] == label)
            .then(|| node["id"].as_str().map(str::to_owned))
            .flatten()
    })
}

#[test]
fn local_callee_still_records_indirect_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("indirect-local")?;
    put(
        &root,
        "decode.ts",
        "function fieldsOf(input: unknown) {\n  return (name: string, parse: (value: unknown) => unknown) => parse(input);\n}\nfunction parseText(value: unknown) { return String(value); }\nexport function decode(input: unknown) {\n  const field = fieldsOf(input);\n  return field(\"id\", parseText);\n}\n",
    )?;
    let graph = graph(&root);
    let parse = node_id(&graph, "parseText()").expect("parseText");
    assert!(has_edge(
        &graph,
        "decode_decode",
        "indirect_call",
        &parse,
        "INFERRED"
    ));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn member_callee_still_records_indirect_arguments() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("indirect-member")?;
    put(
        &root,
        "rows.ts",
        "function isOpen(row: string) { return row.length > 0; }\nexport function openRows(rows: string[]) {\n  return rows.filter(isOpen);\n}\n",
    )?;
    let graph = graph(&root);
    let open = node_id(&graph, "isOpen()").expect("isOpen");
    assert!(has_edge(
        &graph,
        "rows_openrows",
        "indirect_call",
        &open,
        "INFERRED"
    ));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn local_const_call_is_not_treated_as_a_shadow() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("local-const")?;
    put(
        &root,
        "api.ts",
        "export function createApi() {\n  const get = async (path: string) => path;\n  return {\n    load: () => get(\"/item\"),\n  };\n}\n",
    )?;
    put(
        &root,
        "table.ts",
        "export function build(end: number) {\n  const fits = (at: number, n: number) => at >= 0 && at + n <= end;\n  const row = (at: number) => {\n    if (!fits(at, 2)) return null;\n    return at;\n  };\n  return row(0);\n}\n",
    )?;
    let graph = graph(&root);
    let get = node_id(&graph, "get()").expect("local get");
    let load = node_id(&graph, ".load()").expect("load method");
    let fits = node_id(&graph, "fits()").expect("fits");
    let row = node_id(&graph, "row()").expect("row");
    assert!(has_edge(&graph, &load, "calls", &get, "EXTRACTED"));
    assert!(has_edge(&graph, &row, "calls", &fits, "EXTRACTED"));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn member_call_does_not_bind_a_bare_imported_function() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("member-bare")?;
    put(
        &root,
        "api.ts",
        "export function get(key: string) { return key; }\nexport function inner() { return 1; }\n",
    )?;
    put(
        &root,
        "use.ts",
        "import * as ns from \"./api\";\nimport { get } from \"./api\";\nexport function read(table: Map<string, string>, key: string) {\n  return table.get(key);\n}\nexport function load() {\n  return ns.inner() + get(\"k\").length;\n}\n",
    )?;
    let graph = graph(&root);
    assert!(!has_edge(
        &graph,
        "use_read",
        "calls",
        "api_get",
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "use_load",
        "calls",
        "api_inner",
        "EXTRACTED"
    ));
    assert!(has_edge(
        &graph,
        "use_load",
        "calls",
        "api_get",
        "EXTRACTED"
    ));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn json_default_import_reexported_as_a_const() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch("json-reexport")?;
    put(&root, "table.json", "{\"rows\":[1]}\n")?;
    put(
        &root,
        "rows.ts",
        "import data from \"./table.json\";\nexport const ROWS = data;\n",
    )?;
    let graph = graph(&root);
    assert!(has_edge(&graph, "rows", "re_exports", "table", "EXTRACTED"));
    fs::remove_dir_all(root)?;
    Ok(())
}
