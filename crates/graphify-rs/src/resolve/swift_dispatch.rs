// Ported from graphify/swift_dispatch.py:1-46 and graphify/interface_dispatch.py:40-200

use std::collections::{HashMap, HashSet};

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
    let nodes: HashMap<&str, &crate::schema::Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut methods: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    for edge in corpus.edges.iter().filter(|edge| edge.relation == "method") {
        let Some(method) = nodes.get(edge.target.as_str()) else {
            continue;
        };
        if !declared(method) || constructor(method) {
            continue;
        }
        let name = method_label(&method.label);
        if name.is_empty() {
            continue;
        }
        methods
            .entry(edge.source.clone())
            .or_default()
            .entry(name)
            .or_default()
            .insert(method.id.clone());
    }
    let mut implementers: HashMap<String, HashSet<String>> = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "implements")
    {
        if edge.source_file.ends_with(".swift") {
            implementers
                .entry(edge.target.clone())
                .or_default()
                .insert(edge.source.clone());
        }
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "dispatches_to")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let mut edges = Vec::new();
    for (protocol, impls) in implementers {
        let Some(protocol_node) = nodes.get(protocol.as_str()) else {
            continue;
        };
        if !declared(protocol_node) {
            continue;
        }
        let Some(required) = methods.get(&protocol) else {
            continue;
        };
        let gated: Vec<&String> = impls
            .iter()
            .filter(|id| nodes.get(id.as_str()).is_some_and(|node| declared(node)))
            .collect();
        if gated.is_empty() {
            continue;
        }
        let score = match gated.len() {
            1 => 0.85,
            2 => 0.75,
            _ => 0.65,
        };
        for implementer in gated {
            let Some(owned) = methods.get(implementer) else {
                continue;
            };
            let Some(impl_node) = nodes.get(implementer.as_str()) else {
                continue;
            };
            for (name, declared_methods) in required {
                let Some(candidates) = owned.get(name) else {
                    continue;
                };
                if declared_methods.len() != 1 || candidates.len() != 1 {
                    continue;
                }
                let Some(source) = declared_methods.iter().next() else {
                    continue;
                };
                let Some(target) = candidates.iter().next() else {
                    continue;
                };
                if source == target || !existing.insert((source.clone(), target.clone())) {
                    continue;
                }
                edges.push(Edge {
                    source: source.clone(),
                    target: target.clone(),
                    relation: "dispatches_to".to_owned(),
                    context: Some("call".to_owned()),
                    confidence: Confidence::Inferred,
                    confidence_score: Some(score),
                    source_file: impl_node.source_file.clone(),
                    source_location: impl_node.source_location.clone(),
                    weight: Some(1.0),
                    ..Edge::default()
                });
            }
        }
    }
    corpus.edges.extend(edges);
}

fn declared(node: &crate::schema::Node) -> bool {
    node.source_file.ends_with(".swift")
}

fn constructor(node: &crate::schema::Node) -> bool {
    node.metadata
        .as_ref()
        .and_then(|metadata| metadata.get("kind"))
        .and_then(serde_json::Value::as_str)
        == Some("constructor")
}

fn method_label(label: &str) -> String {
    label
        .trim()
        .trim_start_matches('.')
        .split('(')
        .next()
        .unwrap_or("")
        .to_owned()
}
