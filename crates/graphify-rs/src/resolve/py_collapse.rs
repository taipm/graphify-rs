// Ported from graphify/build.py:246-264 and graphify/build.py:2516-2600

use std::collections::HashMap;

use crate::schema::{Confidence, Edge, FileExtraction};

const GENERIC: [&str; 3] = ["references", "uses", "mentions"];
const STRUCTURAL: [&str; 2] = ["method", "contains"];
const USAGE: [&str; 4] = ["calls", "indirect_call", "references", "uses"];

pub fn collapse(corpus: &mut FileExtraction) {
    corpus.edges.sort_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then_with(|| a.target.cmp(&b.target))
            .then_with(|| a.relation.cmp(&b.relation))
    });
    let mut kept: Vec<Edge> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    for edge in corpus.edges.drain(..) {
        if !python_edge(&edge) {
            kept.push(edge);
            continue;
        }
        let key = pair(&edge);
        let Some(&slot) = index.get(&key) else {
            index.insert(key, kept.len());
            kept.push(edge);
            continue;
        };
        let existing = &kept[slot];
        if !python_edge(existing) {
            kept.push(edge);
            continue;
        }
        if wins(&edge, existing) {
            let context = edge.context.clone().or_else(|| existing.context.clone());
            kept[slot] = edge;
            kept[slot].context = context;
        } else if kept[slot].context.is_none() {
            kept[slot].context = edge.context.clone();
        }
    }
    corpus.edges = kept;
    let spoken: std::collections::HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation != "contains")
        .map(pair)
        .collect();
    let functions: std::collections::HashSet<&str> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.ends_with("()"))
        .map(|node| node.id.as_str())
        .collect();
    corpus.edges.retain(|edge| {
        !(edge.relation == "contains"
            && python_edge(edge)
            && functions.contains(edge.source.as_str())
            && spoken.contains(&pair(edge)))
    });
}

fn python_edge(edge: &Edge) -> bool {
    edge.source_file.ends_with(".py") || edge.source_file.ends_with(".pyi")
}

fn pair(edge: &Edge) -> (String, String) {
    if edge.source <= edge.target {
        (edge.source.clone(), edge.target.clone())
    } else {
        (edge.target.clone(), edge.source.clone())
    }
}

fn wins(incoming: &Edge, existing: &Edge) -> bool {
    let reverse = incoming.source == existing.target && incoming.target == existing.source;
    if reverse
        && STRUCTURAL.contains(&existing.relation.as_str())
        && USAGE.contains(&incoming.relation.as_str())
    {
        return false;
    }
    if GENERIC.contains(&incoming.relation.as_str())
        && !GENERIC.contains(&existing.relation.as_str())
    {
        return false;
    }
    if incoming.relation == "imports" && existing.relation == "calls" {
        return false;
    }
    if incoming.relation == existing.relation {
        if rank(incoming.confidence) != rank(existing.confidence) {
            return rank(incoming.confidence) > rank(existing.confidence);
        }
        return true;
    }
    incoming.relation.as_str() > existing.relation.as_str()
}

fn rank(confidence: Confidence) -> u8 {
    match confidence {
        Confidence::Extracted => 3,
        Confidence::Inferred => 2,
        Confidence::Ambiguous => 1,
    }
}
