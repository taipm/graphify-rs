// Ported from graphify/swift_dispatch.py:1-46 and graphify/interface_dispatch.py:40-200

use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

use crate::schema::{Confidence, Edge, FileExtraction};

pub fn resolve(corpus: &mut FileExtraction) {
    let nodes: HashMap<&str, &crate::schema::Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node))
        .collect();
    let mut methods: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "method")
    {
        let Some(method) = nodes.get(edge.target.as_ref()) else {
            continue;
        };
        if !declared(method) || constructor(method) {
            continue;
        }
        let name = method_label(method.label.as_ref());
        if name.is_empty() {
            continue;
        }
        methods
            .entry(edge.source.to_string())
            .or_default()
            .entry(name)
            .or_default()
            .insert(method.id.to_string());
    }
    let mut implementers: HashMap<String, HashSet<String>> = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "implements")
    {
        if edge.source_file.ends_with(".swift") {
            implementers
                .entry(edge.target.to_string())
                .or_default()
                .insert(edge.source.to_string());
        }
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "dispatches_to")
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
        .collect();
    let mut protocols: Vec<String> = implementers.keys().cloned().collect();
    protocols.sort();
    let chunks: Vec<Vec<Edge>> = protocols
        .par_iter()
        .map(|protocol| dispatch_edges(protocol, &implementers, &methods, &nodes))
        .collect();
    let mut edges = Vec::new();
    for chunk in chunks {
        for edge in chunk {
            if existing.insert((edge.source.to_string(), edge.target.to_string())) {
                edges.push(edge);
            }
        }
    }
    corpus.edges.extend(edges);
}

fn dispatch_edges(
    protocol: &str,
    implementers: &HashMap<String, HashSet<String>>,
    methods: &HashMap<String, HashMap<String, HashSet<String>>>,
    nodes: &HashMap<&str, &crate::schema::Node>,
) -> Vec<Edge> {
    let mut edges = Vec::new();
    let Some(protocol_node) = nodes.get(protocol) else {
        return edges;
    };
    if !declared(protocol_node) {
        return edges;
    }
    let Some(required) = methods.get(protocol) else {
        return edges;
    };
    let Some(impls) = implementers.get(protocol) else {
        return edges;
    };
    let mut gated: Vec<&String> = impls
        .iter()
        .filter(|id| nodes.get(id.as_str()).is_some_and(|node| declared(node)))
        .collect();
    gated.sort();
    if gated.is_empty() {
        return edges;
    }
    let score = match gated.len() {
        1 => 0.85,
        2 => 0.75,
        _ => 0.65,
    };
    let mut names: Vec<&String> = required.keys().collect();
    names.sort();
    for implementer in gated {
        let Some(owned) = methods.get(implementer) else {
            continue;
        };
        let Some(impl_node) = nodes.get(implementer.as_str()) else {
            continue;
        };
        for name in &names {
            let Some(declared_methods) = required.get(*name) else {
                continue;
            };
            let Some(candidates) = owned.get(*name) else {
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
            if source == target {
                continue;
            }
            edges.push(Edge {
                source: source.as_str().into(),
                target: target.as_str().into(),
                relation: "dispatches_to".into(),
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
    edges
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
