// Ported from graphify/symbol_resolution.py:148-335 and graphify/extract.py:14324-14391

use std::collections::{HashMap, HashSet};

use crate::schema::FileExtraction;

pub fn redirect_constructors(corpus: &mut FileExtraction) {
    let labels: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.label.as_str()))
        .collect();
    let mut ctor_of = HashMap::new();
    for edge in corpus.edges.iter().filter(|edge| edge.relation == "method") {
        if labels.get(edge.target.as_str()) == Some(&".__init__()") {
            ctor_of.insert(edge.source.clone(), edge.target.clone());
        }
    }
    if ctor_of.is_empty() {
        return;
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "calls")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let mut dropped = Vec::new();
    for (index, edge) in corpus.edges.iter_mut().enumerate() {
        if edge.relation != "calls" {
            continue;
        }
        let Some(ctor) = ctor_of.get(&edge.target) else {
            continue;
        };
        if ctor == &edge.source {
            continue;
        }
        if existing.contains(&(edge.source.clone(), ctor.clone())) {
            dropped.push(index);
            continue;
        }
        existing.insert((edge.source.clone(), ctor.clone()));
        edge.target.clone_from(ctor);
    }
    for index in dropped.into_iter().rev() {
        corpus.edges.remove(index);
    }
}
