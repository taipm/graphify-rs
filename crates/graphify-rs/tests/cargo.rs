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

fn scratch(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = env::temp_dir().join(format!("graphify-rs-{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root)?;
    Ok(root)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn fixture_root(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = scratch(name)?;
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cargo_workspace"),
        &root,
    )?;
    Ok(root)
}

fn extract(root: &Path) -> Result<Value, Box<dyn std::error::Error>> {
    let extracted = graphify_rs::extract_graph(root, &discover(root).files);
    if !extracted.warnings.is_empty() {
        return Err(format!("unexpected warnings: {:?}", extracted.warnings).into());
    }
    Ok(serde_json::to_value(extracted.graph)?)
}

fn golden() -> Result<Value, Box<dyn std::error::Error>> {
    Ok(serde_json::from_str(include_str!(
        "fixtures/cargo_workspace_golden.json"
    ))?)
}

fn rows(items: &Value, fields: &[&str]) -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    let mut kept_rows = BTreeSet::new();
    for item in items.as_array().ok_or("expected an array")? {
        let kept: Map<String, Value> = fields
            .iter()
            .filter_map(|field| Some(((*field).to_owned(), item.get(*field)?.clone())))
            .collect();
        kept_rows.insert(Value::from(kept).to_string());
    }
    Ok(kept_rows)
}

fn graphify(args: &[&str]) -> Result<Output, Box<dyn std::error::Error>> {
    Ok(Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args(args)
        .output()?)
}

fn explain(graph: &Path, query: &str) -> Option<Output> {
    let candidates = [
        env::var_os("GRAPHIFY_BIN").map(PathBuf::from),
        Some(PathBuf::from("graphify")),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Ok(output) = Command::new(&candidate)
            .args(["explain", query, "--graph"])
            .arg(graph)
            .output()
        {
            return Some(output);
        }
    }
    None
}

#[test]
fn cargo_workspace_matches_python_graphify() -> Result<(), Box<dyn std::error::Error>> {
    let root = fixture_root("cargo-golden")?;
    let graph = extract(&root)?;
    let python = golden()?;
    if rows(&graph["nodes"], &NODE_FIELDS)? != rows(&python["nodes"], &NODE_FIELDS)? {
        return Err("cargo workspace nodes differ from upstream".into());
    }
    if rows(&graph["links"], &EDGE_FIELDS)? != rows(&python["links"], &EDGE_FIELDS)? {
        return Err("cargo workspace edges differ from upstream".into());
    }
    let pkg_nodes = graph["nodes"]
        .as_array()
        .ok_or("graph nodes missing")?
        .iter()
        .filter(|node| node["id"].as_str().is_some_and(|id| id.starts_with("pkg_")))
        .count();
    let depends_on = graph["links"]
        .as_array()
        .ok_or("graph links missing")?
        .iter()
        .filter(|edge| edge["relation"] == "depends_on")
        .count();
    if pkg_nodes != 2 || depends_on != 1 {
        return Err(format!("pkg nodes {pkg_nodes}, depends_on {depends_on}").into());
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn explain_pkg_nodes_exit_zero() -> Result<(), Box<dyn std::error::Error>> {
    let root = fixture_root("cargo-explain")?;
    let out = root.join("graphify-out");
    let output = graphify(&[
        "extract",
        root.to_str().ok_or("fixture path is not UTF-8")?,
        "--out",
        out.to_str().ok_or("output path is not UTF-8")?,
    ])?;
    if !output.status.success() {
        return Err(format!("extract failed: {output:?}").into());
    }
    let graph_path = out.join("graph.json");
    let graph: Value = serde_json::from_slice(&fs::read(&graph_path)?)?;
    for query in ["pkg_app", "pkg_core_types"] {
        let found = graph["nodes"]
            .as_array()
            .ok_or("graph nodes missing")?
            .iter()
            .any(|node| node["id"] == query);
        if !found {
            return Err(format!("missing {query}").into());
        }
        if let Some(explained) = explain(&graph_path, query)
            && (!explained.status.success() || explained.status.code() != Some(0))
        {
            let stderr = String::from_utf8_lossy(&explained.stderr);
            let stdout = String::from_utf8_lossy(&explained.stdout);
            return Err(format!(
                "explain {query} exited {:?}: {stdout}{stderr}",
                explained.status.code()
            )
            .into());
        }
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn phase_timing_reports_extract_and_resolve_totals() -> Result<(), Box<dyn std::error::Error>> {
    let root = fixture_root("cargo-phase")?;
    let out = root.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args([
            "extract",
            root.to_str().ok_or("fixture path is not UTF-8")?,
            "--out",
            out.to_str().ok_or("output path is not UTF-8")?,
        ])
        .env("GRAPHIFY_PHASE", "1")
        .output()?;
    if !output.status.success() {
        return Err(format!("extract failed: {output:?}").into());
    }
    let stderr = String::from_utf8(output.stderr)?;
    let extract = stderr
        .lines()
        .find(|line| line.starts_with("extract "))
        .ok_or_else(|| format!("missing extract total in {stderr}"))?;
    let resolve = stderr
        .lines()
        .find(|line| line.starts_with("resolve "))
        .ok_or_else(|| format!("missing resolve total in {stderr}"))?;
    if extract.split_whitespace().nth(1).is_none() {
        return Err(format!("extract total missing a value: {extract}").into());
    }
    if resolve.split_whitespace().nth(1).is_none() {
        return Err(format!("resolve total missing a value: {resolve}").into());
    }
    fs::remove_dir_all(root)?;
    Ok(())
}
