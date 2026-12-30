// Ported from graphify/symbol_resolution.py:148-335 and graphify/extract.py:14324-14391

use std::collections::{HashMap, HashSet};

use crate::schema::FileExtraction;

pub fn redirect_constructors(corpus: &mut FileExtraction) {
    let labels: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_ref(), node.label.as_ref()))
        .collect();
    let mut ctor_of = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "method")
    {
        if labels.get(edge.target.as_ref()) == Some(&".__init__()") {
            ctor_of.insert(edge.source.clone(), edge.target.clone());
        }
    }
    if ctor_of.is_empty() {
        return;
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "calls")
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
        .collect();
    let mut dropped = Vec::new();
    for (index, edge) in corpus.edges.iter_mut().enumerate() {
        if edge.relation.as_ref() != "calls" {
            continue;
        }
        let Some(ctor) = ctor_of.get(edge.target.as_ref()) else {
            continue;
        };
        if ctor == &edge.source {
            continue;
        }
        if existing.contains(&(edge.source.to_string(), ctor.to_string())) {
            dropped.push(index);
            continue;
        }
        existing.insert((edge.source.to_string(), ctor.to_string()));
        edge.target.clone_from(ctor);
    }
    for index in dropped.into_iter().rev() {
        corpus.edges.remove(index);
    }
}
