// Ported from graphify/extract.py:6151-6249

use std::collections::{HashMap, HashSet};

use crate::builtins::LANGUAGE_GLOBALS;
use crate::schema::{FileExtraction, Node};

pub fn merge(corpus: &mut FileExtraction) {
    collapse_modules(corpus);
    let extension_nids: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| is_extension(node))
        .map(|node| node.id.clone())
        .collect();
    if extension_nids.is_empty() {
        return;
    }
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut label_to_canonical: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in &corpus.nodes {
        if extension_nids.contains(&node.id) {
            continue;
        }
        if node.label.is_empty() || !native_family(&node.source_file) {
            continue;
        }
        if LANGUAGE_GLOBALS.contains(&node.label.as_str()) {
            continue;
        }
        if node.source_file.is_empty() || !contained.contains(node.id.as_str()) || !type_like(node)
        {
            continue;
        }
        label_to_canonical
            .entry(node.label.as_str())
            .or_default()
            .push(node.id.as_str());
    }
    let mut remap = HashMap::new();
    for node in &corpus.nodes {
        if !extension_nids.contains(&node.id) {
            continue;
        }
        let Some(candidates) = label_to_canonical.get(node.label.as_str()) else {
            continue;
        };
        if candidates.len() != 1 {
            continue;
        }
        if candidates[0] != node.id {
            remap.insert(node.id.clone(), candidates[0].to_owned());
        }
    }
    if remap.is_empty() {
        strip_extension_flags(corpus);
        return;
    }
    corpus.nodes.retain(|node| !remap.contains_key(&node.id));
    let mut rewritten = Vec::new();
    let mut seen = HashSet::new();
    for mut edge in corpus.edges.drain(..) {
        let src0 = edge.source.clone();
        let tgt0 = edge.target.clone();
        if let Some(src) = remap.get(&src0) {
            edge.source.clone_from(src);
        }
        if let Some(tgt) = remap.get(&tgt0) {
            edge.target.clone_from(tgt);
        }
        if edge.source == src0 && edge.target == tgt0 {
            seen.insert(edge_key(&edge));
            rewritten.push(edge);
            continue;
        }
        if edge.source == edge.target {
            continue;
        }
        let key = edge_key(&edge);
        if seen.insert(key) {
            rewritten.push(edge);
        }
    }
    corpus.edges = rewritten;
    for raw in &mut corpus.raw_calls {
        if let Some(caller) = remap.get(&raw.caller_nid) {
            raw.caller_nid.clone_from(caller);
        }
    }
    strip_extension_flags(corpus);
}

fn collapse_modules(corpus: &mut FileExtraction) {
    let mut canonical: HashMap<String, String> = HashMap::new();
    let mut remap = HashMap::new();
    for node in &corpus.nodes {
        if node.node_type.as_deref() != Some("module") {
            continue;
        }
        if let Some(kept) = canonical.get(&node.label) {
            if kept != &node.id {
                remap.insert(node.id.clone(), kept.clone());
            }
        } else {
            canonical.insert(node.label.clone(), node.id.clone());
        }
    }
    if remap.is_empty() {
        let mut seen = HashSet::new();
        corpus.nodes.retain(|node| {
            node.node_type.as_deref() != Some("module") || seen.insert(node.id.clone())
        });
        return;
    }
    corpus.nodes.retain(|node| !remap.contains_key(&node.id));
    for edge in &mut corpus.edges {
        if let Some(src) = remap.get(&edge.source) {
            edge.source.clone_from(src);
        }
        if let Some(tgt) = remap.get(&edge.target) {
            edge.target.clone_from(tgt);
        }
    }
}

fn strip_extension_flags(corpus: &mut FileExtraction) {
    for node in &mut corpus.nodes {
        if let Some(metadata) = node.metadata.as_mut() {
            metadata.remove("swift_extension");
            if metadata.is_empty() {
                node.metadata = None;
            }
        }
    }
}

fn is_extension(node: &Node) -> bool {
    node.metadata
        .as_ref()
        .and_then(|metadata| metadata.get("swift_extension"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn type_like(node: &Node) -> bool {
    let label = node.label.trim();
    !label.is_empty()
        && !label.ends_with(')')
        && !label.starts_with('.')
        && !label.contains('.')
        && node.file_type == crate::schema::FileType::Code
}

fn native_family(source_file: &str) -> bool {
    let lower = source_file.to_ascii_lowercase();
    [
        ".swift", ".m", ".mm", ".c", ".h", ".cpp", ".cc", ".cxx", ".hpp", ".cu", ".cuh", ".metal",
        ".ino",
    ]
    .iter()
    .any(|suffix| lower.ends_with(suffix))
}

fn edge_key(edge: &crate::schema::Edge) -> (String, String, String, String, Option<String>) {
    (
        edge.source.clone(),
        edge.target.clone(),
        edge.relation.clone(),
        edge.source_file.clone(),
        edge.source_location.clone(),
    )
}
