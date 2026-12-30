// Ported from graphify/extract.py:11135-11285

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::resolve::calls::call_edge;
use crate::schema::{Confidence, Edge, FileExtraction, Node, RustReceiver};

pub type MethodIndex<'c> = HashMap<(&'c str, &'c str), BTreeSet<&'c str>>;

pub fn resolve(corpus: &FileExtraction) -> Vec<Edge> {
    let methods = method_index(corpus);
    let contained = edge_targets(corpus, "contains");
    let mut by_label: HashMap<&str, Vec<&Node>> = HashMap::new();
    let mut by_impl_key: HashMap<&str, Vec<&Node>> = HashMap::new();
    for node in corpus
        .nodes
        .iter()
        .filter(|node| node.source_file.ends_with(".rs"))
    {
        by_label.entry(&node.label).or_default().push(node);
        if let Some(impl_key) = &node.rust_impl_key {
            by_impl_key.entry(impl_key).or_default().push(node);
        }
    }

    let mut called = called_pairs(corpus);
    let mut resolved = Vec::new();
    for raw_call in &corpus.raw_calls {
        let Some(RustReceiver::SelfType { name, impl_key }) = &raw_call.rust_receiver else {
            continue;
        };
        let named = by_label
            .get(name.as_str())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let owners = if let Some(impl_key) = impl_key {
            let declarations: u32 = named
                .iter()
                .filter_map(|node| node.rust_declaration_count)
                .sum();
            let keyed = by_impl_key.get(impl_key.as_str()).map(Vec::as_slice);
            keyed.filter(|_| declarations == 1).unwrap_or_default()
        } else {
            let declarations = named
                .iter()
                .filter(|node| contained.contains(node.id.as_ref()))
                .count();
            if declarations >= 2 { &[] } else { named }
        };
        let owners = owners.iter().map(|node| node.id.as_ref());
        if let Some(target) = sole_method(&methods, owners, &raw_call.callee)
            && target != raw_call.caller_nid.as_ref()
            && called.insert((&raw_call.caller_nid, target))
        {
            resolved.push(call_edge(raw_call, target, Confidence::Extracted));
        }
    }
    resolved
}

pub fn method_index(corpus: &FileExtraction) -> MethodIndex<'_> {
    let names: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| {
            let name = node.label.trim_matches(['(', ')']).trim_start_matches('.');
            (node.id.as_ref(), name)
        })
        .collect();
    let mut methods = MethodIndex::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "method")
    {
        if let Some(name) = names.get(edge.target.as_ref()) {
            methods
                .entry((&edge.source, name))
                .or_default()
                .insert(&edge.target);
        }
    }
    methods
}

pub fn edge_targets<'c>(corpus: &'c FileExtraction, relation: &str) -> HashSet<&'c str> {
    corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == relation)
        .map(|edge| edge.target.as_ref())
        .collect()
}

pub fn called_pairs(corpus: &FileExtraction) -> HashSet<(&str, &str)> {
    corpus
        .edges
        .iter()
        .filter(|edge| edge.relation.as_ref() == "calls")
        .map(|edge| (edge.source.as_ref(), edge.target.as_ref()))
        .collect()
}

pub fn sole_method<'c>(
    methods: &MethodIndex<'c>,
    owners: impl Iterator<Item = &'c str>,
    name: &'c str,
) -> Option<&'c str> {
    let candidates: BTreeSet<&str> = owners
        .filter_map(|owner| methods.get(&(owner, name)))
        .flatten()
        .copied()
        .collect();
    candidates
        .first()
        .copied()
        .filter(|_| candidates.len() == 1)
}
