// Ported from graphify/manifest_ingest.py:73-141 and graphify/manifest_ingest.py:230-260

use std::collections::BTreeSet;

use toml::{Table, Value};

use crate::ids::make_id;
use crate::schema::{Confidence, Edge, FileExtraction, FileType, Node};

const MAX_MANIFEST_BYTES: usize = 2_000_000;

pub fn extract(path: &str, source: &str) -> Result<FileExtraction, String> {
    if source.len() > MAX_MANIFEST_BYTES {
        return Err("manifest too large to index".to_owned());
    }
    let data: Table = source
        .parse()
        .map_err(|error: toml::de::Error| error.to_string())?;
    let Some(package) = cargo_package(&data) else {
        return Ok(FileExtraction::default());
    };
    let pkg_id = make_id(&["pkg", &package.name]);
    let nodes = vec![Node {
        id: pkg_id.clone().into(),
        label: package.name.into(),
        file_type: FileType::Code,
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        node_type: Some("package".to_owned()),
        ecosystem: Some("cargo".to_owned()),
        version: package.version,
        ..Node::default()
    }];
    let mut edges = Vec::new();
    let mut seen = BTreeSet::new();
    for dep in package.deps {
        if dep.is_empty() {
            continue;
        }
        let dep_id = make_id(&["pkg", &dep]);
        if dep_id == pkg_id || !seen.insert(dep_id.clone()) {
            continue;
        }
        edges.push(Edge {
            source: pkg_id.clone().into(),
            target: dep_id.into(),
            relation: "depends_on".into(),
            context: Some("dependency".to_owned()),
            confidence: Confidence::Extracted,
            confidence_score: Some(1.0),
            source_file: path.to_owned().into(),
            source_location: Some("L1".to_owned()),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
    Ok(FileExtraction {
        nodes,
        edges,
        ..FileExtraction::default()
    })
}

struct CargoPackage {
    name: String,
    version: Option<String>,
    deps: Vec<String>,
}

fn cargo_package(data: &Table) -> Option<CargoPackage> {
    let package = data.get("package").and_then(Value::as_table);
    let name = package
        .and_then(|package| package.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())?;
    let version = package
        .and_then(|package| package.get("version"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut deps = coerce_deps(data.get("dependencies"));
    if let Some(targets) = data.get("target").and_then(Value::as_table) {
        for cfg in targets.values() {
            if let Some(table) = cfg.as_table() {
                deps.extend(coerce_deps(table.get("dependencies")));
            }
        }
    }
    Some(CargoPackage {
        name: name.to_owned(),
        version,
        deps,
    })
}

fn coerce_deps(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Table(table)) => table.keys().cloned().collect(),
        Some(Value::Array(items)) => items.iter().filter_map(array_dep_name).collect(),
        _ => Vec::new(),
    }
}

fn array_dep_name(item: &Value) -> Option<String> {
    if let Some(name) = item.as_str() {
        return Some(name.to_owned());
    }
    item.as_table()
        .and_then(|table| table.keys().next().cloned())
}
