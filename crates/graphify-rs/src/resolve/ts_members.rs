// Ported from graphify/extract.py:7501-7600 and graphify/extract.py:7660-7750

use std::collections::HashMap;
use std::path::Path;

use crate::schema::{Confidence, Edge, FileExtraction};
use crate::typescript::is_js_ts;

pub fn resolve(_root: &Path, corpus: &mut FileExtraction) {
    let pending: Vec<_> = corpus
        .raw_calls
        .iter()
        .filter(|call| is_js_ts(&call.source_file) && call.is_member_call)
        .cloned()
        .collect();
    corpus
        .raw_calls
        .retain(|call| !(is_js_ts(&call.source_file) && call.is_member_call));
    let methods = method_index(corpus);
    let heritage = heritage_index(corpus);
    let mut extra = Vec::new();
    for call in pending {
        if call.receiver.as_deref() == Some("this")
            && let Some(owner) = owner_of(corpus, &call.caller_nid)
            && let Some(target) = inherited_method(&methods, &heritage, &owner, &call.callee)
        {
            extra.push(member_edge(&call, &target, Confidence::Extracted));
            continue;
        }
        if call.receiver.as_deref() == Some("super")
            && let Some(owner) = call.receiver_type.as_deref()
            && let Some(base) = heritage.get(owner)
            && let Some(target) = methods.get(&(base.clone(), call.callee.clone()))
        {
            extra.push(member_edge(&call, target, Confidence::Extracted));
            continue;
        }
        if let Some(receiver) = call.receiver.as_deref()
            && receiver.chars().next().is_some_and(char::is_uppercase)
            && let Some(class_id) = class_id(corpus, &call.source_file, receiver)
                .or_else(|| unique_class(corpus, receiver))
            && let Some(target) = methods.get(&(class_id, call.callee.clone()))
        {
            extra.push(member_edge(&call, target, Confidence::Extracted));
            continue;
        }
        if let Some(receiver) = call.receiver.as_deref()
            && let Some(target) =
                namespace_member(corpus, &call.source_file, receiver, &call.callee)
        {
            extra.push(member_edge(&call, &target, Confidence::Extracted));
            continue;
        }
        if typed_scope(corpus, &call)
            && let Some(type_name) = call.receiver_type.as_deref()
            && let Some(type_id) = visible_type(corpus, &call.source_file, type_name)
            && let Some(target) = methods.get(&(type_id, call.callee.clone()))
        {
            extra.push(member_edge(&call, target, Confidence::Inferred));
        }
    }
    corpus.edges.extend(extra);
}

fn method_index(corpus: &FileExtraction) -> HashMap<(String, String), String> {
    let labels: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.label.as_str()))
        .collect();
    let mut methods = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation != "method" {
            continue;
        }
        let Some(label) = labels.get(edge.target.as_str()) else {
            continue;
        };
        let name = label.trim_end_matches("()").trim_start_matches('.');
        methods.insert((edge.source.clone(), name.to_owned()), edge.target.clone());
    }
    methods
}

fn owner_of(corpus: &FileExtraction, caller: &str) -> Option<String> {
    corpus.edges.iter().find_map(|edge| {
        (edge.relation == "method" && edge.target == caller).then(|| edge.source.clone())
    })
}

fn inherited_method(
    methods: &HashMap<(String, String), String>,
    heritage: &HashMap<String, String>,
    owner: &str,
    callee: &str,
) -> Option<String> {
    let mut current = owner.to_owned();
    for _ in 0..16 {
        if let Some(target) = methods.get(&(current.clone(), callee.to_owned())) {
            return Some(target.clone());
        }
        current = heritage.get(&current)?.clone();
    }
    None
}

fn heritage_index(corpus: &FileExtraction) -> HashMap<String, String> {
    corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "inherits")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect()
}

fn class_id(corpus: &FileExtraction, path: &str, name: &str) -> Option<String> {
    corpus.nodes.iter().find_map(|node| {
        (node.source_file == path && node.label == name && node.callable_class)
            .then(|| node.id.clone())
    })
}

fn unique_class(corpus: &FileExtraction, name: &str) -> Option<String> {
    let matches: Vec<&str> = corpus
        .nodes
        .iter()
        .filter(|node| node.label == name && node.callable_class && is_js_ts(&node.source_file))
        .map(|node| node.id.as_str())
        .collect();
    match matches.as_slice() {
        [id] => Some((*id).to_owned()),
        _ => None,
    }
}

fn typed_scope(corpus: &FileExtraction, call: &crate::schema::RawCall) -> bool {
    if corpus
        .edges
        .iter()
        .any(|edge| edge.relation == "method" && edge.target == call.caller_nid)
    {
        return true;
    }
    corpus.edges.iter().any(|edge| {
        edge.relation == "contains"
            && edge.target == call.caller_nid
            && corpus.nodes.iter().any(|node| {
                node.id == edge.source
                    && node.source_file == call.source_file
                    && node.label == file_label(&node.source_file)
            })
    })
}

fn visible_type(corpus: &FileExtraction, path: &str, name: &str) -> Option<String> {
    let matches: Vec<&str> = corpus
        .nodes
        .iter()
        .filter(|node| {
            node.label == name
                && node.callable_class
                && is_js_ts(&node.source_file)
                && (node.source_file == path
                    || imported_symbol(corpus, path, &node.id)
                    || imported_file(corpus, path, &node.source_file))
        })
        .map(|node| node.id.as_str())
        .collect();
    match matches.as_slice() {
        [id] => Some((*id).to_owned()),
        _ => None,
    }
}

fn imported_file(corpus: &FileExtraction, from: &str, to: &str) -> bool {
    corpus.edges.iter().any(|edge| {
        edge.source_file == from
            && (edge.relation == "imports_from" || edge.relation == "imports")
            && corpus
                .nodes
                .iter()
                .any(|node| node.id == edge.target && node.source_file == to)
    })
}

fn namespace_member(
    corpus: &FileExtraction,
    path: &str,
    receiver: &str,
    callee: &str,
) -> Option<String> {
    let imported_files: Vec<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.source_file == path && edge.relation == "imports_from")
        .filter_map(|edge| {
            corpus.nodes.iter().find_map(|node| {
                (node.id == edge.target && node.label == file_label(&node.source_file))
                    .then_some(node.source_file.as_str())
            })
        })
        .collect();
    let _ = receiver;
    let matches: Vec<&str> = corpus
        .nodes
        .iter()
        .filter(|node| {
            imported_files.contains(&node.source_file.as_str())
                && node.label.trim_end_matches("()") == callee
                && node.callable
                && !node.label.starts_with('.')
        })
        .map(|node| node.id.as_str())
        .collect();
    match matches.as_slice() {
        [id] => Some((*id).to_owned()),
        _ => None,
    }
}

fn file_label(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn imported_symbol(corpus: &FileExtraction, from: &str, target: &str) -> bool {
    corpus
        .edges
        .iter()
        .any(|edge| edge.source_file == from && edge.relation == "imports" && edge.target == target)
}

fn member_edge(call: &crate::schema::RawCall, target: &str, confidence: Confidence) -> Edge {
    Edge {
        source: call.caller_nid.clone(),
        target: target.to_owned(),
        relation: "calls".to_owned(),
        context: Some("call".to_owned()),
        confidence,
        confidence_score: Some(if confidence == Confidence::Inferred {
            0.85
        } else {
            1.0
        }),
        source_file: call.source_file.clone(),
        source_location: call.source_location.clone(),
        weight: Some(1.0),
        ..Edge::default()
    }
}
