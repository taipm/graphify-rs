// Ported from graphify/extract.py:6151-6249

use std::collections::{HashMap, HashSet};

use crate::schema::FileExtraction;

pub fn merge(corpus: &mut FileExtraction) {
    let extensions: HashSet<String> = corpus
        .nodes
        .iter()
        .filter(|node| marked(node, "swift_extension"))
        .map(|node| node.id.clone())
        .collect();
    if extensions.is_empty() {
        strip_marks(corpus);
        return;
    }
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut canonical: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if extensions.contains(&node.id) || node.source_file.is_empty() {
            continue;
        }
        if !node.source_file.ends_with(".swift") || !contained.contains(node.id.as_str()) {
            continue;
        }
        canonical
            .entry(node.label.clone())
            .or_default()
            .push(node.id.clone());
    }
    let mut rewrite = HashMap::new();
    for node in &corpus.nodes {
        if !extensions.contains(&node.id) {
            continue;
        }
        if let Some(ids) = canonical.get(&node.label)
            && let [target] = ids.as_slice()
        {
            rewrite.insert(node.id.clone(), target.clone());
        }
    }
    if rewrite.is_empty() {
        strip_marks(corpus);
        return;
    }
    for edge in &mut corpus.edges {
        if let Some(target) = rewrite.get(&edge.source) {
            edge.source.clone_from(target);
        }
        if let Some(target) = rewrite.get(&edge.target) {
            edge.target.clone_from(target);
        }
    }
    corpus.nodes.retain(|node| !rewrite.contains_key(&node.id));
    corpus.edges.retain(|edge| edge.source != edge.target);
    strip_marks(corpus);
}

fn marked(node: &crate::schema::Node, key: &str) -> bool {
    node.metadata
        .as_ref()
        .and_then(|metadata| metadata.get(key))
        .and_then(serde_json::Value::as_bool)
        == Some(true)
}

fn strip_marks(corpus: &mut FileExtraction) {
    for node in &mut corpus.nodes {
        let Some(metadata) = node.metadata.as_mut() else {
            continue;
        };
        metadata.remove("swift_extension");
        metadata.remove("swift_protocol");
        if metadata.is_empty() {
            node.metadata = None;
        }
    }
}
