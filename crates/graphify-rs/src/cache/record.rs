use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::schema::{Edge, FileExtraction, Node, PythonImport, RustUse};

pub fn encode(extraction: &FileExtraction) -> Option<Value> {
    let mut value = serde_json::to_value(extraction).ok()?;
    inject_nodes(&mut value, &extraction.nodes)?;
    inject_edges(&mut value, &extraction.edges)?;
    Some(value)
}

pub fn decode(value: Value) -> Option<FileExtraction> {
    let mut extraction: FileExtraction = serde_json::from_value(value.clone()).ok()?;
    restore_nodes(&value, &mut extraction.nodes)?;
    restore_edges(&value, &mut extraction.edges)?;
    Some(extraction)
}

fn inject_nodes(value: &mut Value, nodes: &[Node]) -> Option<()> {
    let items = value.get_mut("nodes")?.as_array_mut()?;
    if items.len() != nodes.len() {
        return None;
    }
    for (item, node) in items.iter_mut().zip(nodes) {
        let object = item.as_object_mut()?;
        insert_optional_string(object, "origin_file", node.origin_file.as_deref());
        object.insert(
            "rust_use_roots".to_owned(),
            serde_json::to_value(&node.rust_use_roots).ok()?,
        );
    }
    Some(())
}

fn inject_edges(value: &mut Value, edges: &[Edge]) -> Option<()> {
    let items = value.get_mut("edges")?.as_array_mut()?;
    if items.len() != edges.len() {
        return None;
    }
    for (item, edge) in items.iter_mut().zip(edges) {
        let object = item.as_object_mut()?;
        object.insert(
            "rust_use".to_owned(),
            optional_value(edge.rust_use.as_ref())?,
        );
        object.insert(
            "python_import".to_owned(),
            optional_value(edge.python_import.as_ref())?,
        );
        insert_optional_string(object, "local_alias", edge.local_alias.as_deref());
        object.insert(
            "python_body_import".to_owned(),
            Value::Bool(edge.python_body_import),
        );
    }
    Some(())
}

fn restore_nodes(value: &Value, nodes: &mut [Node]) -> Option<()> {
    let items = value.get("nodes")?.as_array()?;
    if items.len() != nodes.len() {
        return None;
    }
    for (item, node) in items.iter().zip(nodes) {
        let object = item.as_object()?;
        node.origin_file = optional_string(object, "origin_file")?;
        node.rust_use_roots = match object.get("rust_use_roots") {
            Some(roots) => serde_json::from_value::<BTreeSet<String>>(roots.clone()).ok()?,
            None => BTreeSet::new(),
        };
    }
    Some(())
}

fn restore_edges(value: &Value, edges: &mut [Edge]) -> Option<()> {
    let items = value.get("edges")?.as_array()?;
    if items.len() != edges.len() {
        return None;
    }
    for (item, edge) in items.iter().zip(edges) {
        let object = item.as_object()?;
        edge.rust_use = optional_parsed::<RustUse>(object, "rust_use")?;
        edge.python_import = optional_parsed::<PythonImport>(object, "python_import")?;
        edge.local_alias = optional_string(object, "local_alias")?;
        edge.python_body_import =
            object.get("python_body_import").and_then(Value::as_bool) == Some(true);
    }
    Some(())
}

fn insert_optional_string(object: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    object.insert(
        key.to_owned(),
        value.map_or(Value::Null, |text| Value::String(text.to_owned())),
    );
}

fn optional_value<T: serde::Serialize>(value: Option<&T>) -> Option<Value> {
    match value {
        Some(value) => serde_json::to_value(value).ok(),
        None => Some(Value::Null),
    }
}

fn optional_string(object: &Map<String, Value>, key: &str) -> Option<Option<String>> {
    match object.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    }
}

fn optional_parsed<T: serde::de::DeserializeOwned>(
    object: &Map<String, Value>,
    key: &str,
) -> Option<Option<T>> {
    match object.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(value) => Some(Some(serde_json::from_value(value.clone()).ok()?)),
    }
}
