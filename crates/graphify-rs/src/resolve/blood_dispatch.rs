// Ported from graphify/blood_dispatch.py:34-130

use std::collections::{HashMap, HashSet};

use crate::schema::{Confidence, Edge, FileExtraction};
use std::sync::Arc;

pub fn resolve(corpus: &mut FileExtraction) {
    let mut label_of = HashMap::new();
    let mut is_blood = HashSet::new();
    let mut file_of = HashMap::new();
    let mut free_fns: HashMap<String, HashSet<String>> = HashMap::new();
    let mut bare_named: HashMap<String, HashSet<String>> = HashMap::new();
    for node in &corpus.nodes {
        label_of.insert(node.id.clone(), node.label.clone());
        if !node.source_file.ends_with(".blood") {
            continue;
        }
        is_blood.insert(node.id.clone());
        file_of.insert(node.id.clone(), node.source_file.clone());
        if node.label.ends_with("()") && !node.label.starts_with('.') {
            free_fns
                .entry(node.label[..node.label.len() - 2].to_owned())
                .or_default()
                .insert(node.id.to_string());
        } else if !node.label.is_empty()
            && !node.label.contains('(')
            && !node.label.starts_with('.')
        {
            bare_named
                .entry(node.label.to_string())
                .or_default()
                .insert(node.id.to_string());
        }
    }
    if is_blood.is_empty() {
        return;
    }

    let mut methods_of: HashMap<String, HashMap<String, HashSet<String>>> = HashMap::new();
    let mut container_of = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation.as_ref() == "method" && is_blood.contains(edge.source.as_ref()) {
            let label = label_of
                .get(edge.target.as_ref())
                .map(|label| label.as_ref())
                .unwrap_or("");
            if label.starts_with('.') && label.ends_with("()") {
                methods_of
                    .entry(edge.source.to_string())
                    .or_default()
                    .entry(label[1..label.len() - 2].to_owned())
                    .or_default()
                    .insert(edge.target.to_string());
            }
        } else if edge.relation.as_ref() == "contains" && is_blood.contains(edge.target.as_ref()) {
            container_of.insert(edge.target.clone(), edge.source.clone());
        }
    }

    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| {
            edge.relation.as_ref() == "calls" || edge.relation.as_ref() == "indirect_call"
        })
        .map(|edge| (edge.source.to_string(), edge.target.to_string()))
        .collect();

    let mut added = Vec::new();
    for raw in &corpus.raw_calls {
        if !raw.is_member_call {
            continue;
        }
        let Some(path) = raw.receiver.as_deref() else {
            continue;
        };
        let segs: Vec<&str> = path.split('.').collect();
        if segs.len() < 2 || raw.callee.is_empty() || !is_blood.contains(&raw.caller_nid) {
            continue;
        }
        let receiver_last = segs[segs.len() - 2];
        let mut target = None;
        if receiver_last.chars().next().is_some_and(char::is_uppercase) {
            let mut cands = HashSet::new();
            if let Some(types) = bare_named.get(receiver_last) {
                for type_nid in types {
                    if let Some(methods) = methods_of
                        .get(type_nid)
                        .and_then(|m| m.get(raw.callee.as_ref()))
                    {
                        cands.extend(methods.iter().cloned());
                    }
                }
            }
            target = choose(&cands, raw.caller_nid.as_ref(), &file_of);
        }
        if target.is_none() {
            let namespace = segs[..segs.len() - 1].join(".");
            let cands: HashSet<String> = free_fns
                .get(raw.callee.as_ref())
                .into_iter()
                .flatten()
                .filter(|nid| {
                    container_of
                        .get(nid.as_str())
                        .and_then(|container| label_of.get(container.as_ref()))
                        .is_some_and(|label| label.as_ref() == namespace)
                })
                .cloned()
                .collect();
            target = choose(&cands, raw.caller_nid.as_ref(), &file_of);
        }
        let Some(target) = target else {
            continue;
        };
        let pair = (raw.caller_nid.to_string(), target);
        if !existing.insert(pair.clone()) {
            continue;
        }
        added.push(Edge {
            source: Arc::from(pair.0),
            target: Arc::from(pair.1),
            relation: Arc::from("calls".to_owned()),
            confidence: Confidence::Inferred,
            context: Some("call".to_owned()),
            source_file: raw.source_file.clone(),
            source_location: raw.source_location.clone(),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
    corpus.edges.extend(added);
}

fn choose(
    cands: &HashSet<String>,
    caller: &str,
    file_of: &HashMap<Arc<str>, Arc<str>>,
) -> Option<String> {
    let cands: HashSet<&String> = cands.iter().filter(|id| id.as_str() != caller).collect();
    if cands.len() == 1 {
        return cands.into_iter().next().cloned();
    }
    if cands.len() > 1 {
        let same: HashSet<&String> = cands
            .iter()
            .copied()
            .filter(|id| file_of.get(id.as_str()) == file_of.get(caller))
            .collect();
        if same.len() == 1 {
            return same.into_iter().next().cloned();
        }
    }
    None
}
