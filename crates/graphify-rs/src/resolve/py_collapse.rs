// Ported from graphify/build.py:246-264 and graphify/build.py:2516-2600

use std::collections::HashMap;

use crate::schema::{Confidence, Edge, FileExtraction};

const GENERIC: [&str; 3] = ["references", "uses", "mentions"];
const STRUCTURAL: [&str; 2] = ["method", "contains"];
const USAGE: [&str; 4] = ["calls", "indirect_call", "references", "uses"];

pub fn collapse(corpus: &mut FileExtraction) {
    stable_sort(&mut corpus.edges);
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
        .filter(|edge| edge.relation.as_ref() != "contains")
        .map(pair)
        .collect();
    let functions: std::collections::HashSet<&str> = corpus
        .nodes
        .iter()
        .filter(|node| node.label.ends_with("()"))
        .map(|node| node.id.as_ref())
        .collect();
    corpus.edges.retain(|edge| {
        !(edge.relation.as_ref() == "contains"
            && python_edge(edge)
            && functions.contains(edge.source.as_ref())
            && spoken.contains(&pair(edge)))
    });
}

fn python_edge(edge: &Edge) -> bool {
    edge.source_file.ends_with(".py") || edge.source_file.ends_with(".pyi")
}

fn pair(edge: &Edge) -> (String, String) {
    if edge.source <= edge.target {
        (edge.source.to_string(), edge.target.to_string())
    } else {
        (edge.target.to_string(), edge.source.to_string())
    }
}

fn wins(incoming: &Edge, existing: &Edge) -> bool {
    let reverse = incoming.source == existing.target && incoming.target == existing.source;
    if reverse
        && STRUCTURAL.contains(&existing.relation.as_ref())
        && USAGE.contains(&incoming.relation.as_ref())
    {
        return false;
    }
    if GENERIC.contains(&incoming.relation.as_ref())
        && !GENERIC.contains(&existing.relation.as_ref())
    {
        return false;
    }
    if incoming.relation.as_ref() == "imports" && existing.relation.as_ref() == "calls" {
        return false;
    }
    if incoming.relation == existing.relation {
        if rank(incoming.confidence) != rank(existing.confidence) {
            return rank(incoming.confidence) > rank(existing.confidence);
        }
        return true;
    }
    incoming.relation.as_ref() > existing.relation.as_ref()
}

fn stable_sort(edges: &mut Vec<Edge>) {
    use rayon::prelude::*;
    let mut keyed: Vec<(usize, Edge)> = std::mem::take(edges).into_iter().enumerate().collect();
    keyed.par_sort_by(|left, right| {
        left.1
            .source
            .cmp(&right.1.source)
            .then_with(|| left.1.target.cmp(&right.1.target))
            .then_with(|| left.1.relation.cmp(&right.1.relation))
            .then_with(|| left.0.cmp(&right.0))
    });
    edges.extend(keyed.into_iter().map(|(_, edge)| edge));
}

fn rank(confidence: Confidence) -> u8 {
    match confidence {
        Confidence::Extracted => 3,
        Confidence::Inferred => 2,
        Confidence::Ambiguous => 1,
    }
}
