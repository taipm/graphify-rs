// Ported from graphify/extract.py:7501-7986

use std::collections::{HashMap, HashSet};

use crate::resolve::calls::call_edge;
use crate::schema::{Confidence, FileExtraction, Node};

pub fn resolve(corpus: &mut FileExtraction) {
    let nodes: HashMap<String, Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.clone()))
        .collect();
    let file_of = file_of_nodes(corpus);
    let methods = method_index(corpus, &nodes);
    let types = type_index(corpus, &nodes);
    let imported = import_sets(corpus);
    let existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    corpus.edges.retain(|edge| {
        edge.relation != "uses"
            || crate::resolve::paths::language(&edge.source_file)
                != Some(crate::discover::Language::TypeScript)
    });
    correct_direct_calls(corpus);
    let mut added = Vec::new();
    let mut seen = existing;
    for call in &corpus.raw_calls {
        if !call.is_member_call {
            continue;
        }
        let Some(receiver) = call.receiver.as_deref() else {
            continue;
        };
        let Some(type_name) = receiver_type(call, receiver, &nodes, &file_of) else {
            continue;
        };
        let Some(type_ids) = types.get(&normalize_key(&type_name)) else {
            continue;
        };
        let caller_file = file_of.get(&call.caller_nid);
        let visible: Vec<&String> = type_ids
            .iter()
            .filter(|id| visible_type(id, caller_file, &file_of, &imported))
            .collect();
        let [type_id] = visible.as_slice() else {
            continue;
        };
        let Some(method) = methods.get(&((*type_id).clone(), call.callee.clone())) else {
            continue;
        };
        if method == &call.caller_nid || !seen.insert((call.caller_nid.clone(), method.clone())) {
            continue;
        }
        let type_qualified =
            receiver.chars().next().is_some_and(char::is_uppercase) && !call.python_receiver_local;
        let confidence = if type_qualified {
            Confidence::Extracted
        } else {
            Confidence::Inferred
        };
        added.push(call_edge(call, method, confidence));
    }
    corpus.edges.extend(added);
}

fn correct_direct_calls(corpus: &mut FileExtraction) {
    let node_file: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.source_file.clone()))
        .collect();
    let files: HashMap<String, String> = corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && node.label == crate::resolve::paths::file_name(&node.source_file)
        })
        .map(|node| (node.source_file.clone(), node.id.clone()))
        .collect();
    let imports_from: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports_from")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let imported_symbols: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "imports")
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    corpus.edges.retain(|edge| {
        if edge.relation != "calls"
            || crate::resolve::paths::language(&edge.source_file)
                != Some(crate::discover::Language::TypeScript)
        {
            return true;
        }
        let Some(caller_file) = node_file.get(&edge.source) else {
            return true;
        };
        let Some(target_file) = node_file.get(&edge.target) else {
            return true;
        };
        if caller_file == target_file || target_file.is_empty() {
            return true;
        }
        let (Some(caller_fid), Some(target_fid)) = (files.get(caller_file), files.get(target_file))
        else {
            return false;
        };
        imports_from.contains(&(caller_fid.clone(), target_fid.clone()))
            || imported_symbols.contains(&(caller_fid.clone(), edge.target.clone()))
    });
    for edge in &mut corpus.edges {
        if edge.relation != "calls"
            || crate::resolve::paths::language(&edge.source_file)
                != Some(crate::discover::Language::TypeScript)
        {
            continue;
        }
        let Some(caller_file) = node_file.get(&edge.source) else {
            continue;
        };
        let Some(target_file) = node_file.get(&edge.target) else {
            continue;
        };
        let imported = files.get(caller_file).is_some_and(|caller_fid| {
            files.get(target_file).is_some_and(|target_fid| {
                imports_from.contains(&(caller_fid.clone(), target_fid.clone()))
            }) || imported_symbols.contains(&(caller_fid.clone(), edge.target.clone()))
        });
        if caller_file == target_file || imported {
            edge.confidence = Confidence::Extracted;
            edge.confidence_score = Some(1.0);
        }
    }
}

fn receiver_type(
    call: &crate::schema::RawCall,
    receiver: &str,
    nodes: &HashMap<String, Node>,
    file_of: &HashMap<String, String>,
) -> Option<String> {
    if receiver == "this" || receiver == "super" {
        return call.receiver_type.clone();
    }
    if call.python_receiver_local {
        if let Some(owner) = file_of.get(&call.caller_nid)
            && let Some(class) = class_in_file(nodes, owner, call.receiver_type.as_deref())
        {
            return field_type(nodes, &class, receiver).or_else(|| call.receiver_type.clone());
        }
        return call.receiver_type.clone();
    }
    if let Some(ty) = &call.receiver_type {
        return Some(ty.clone());
    }
    if receiver.chars().next().is_some_and(char::is_uppercase) {
        return Some(receiver.to_owned());
    }
    None
}

fn class_in_file(nodes: &HashMap<String, Node>, file: &str, hint: Option<&str>) -> Option<String> {
    if let Some(hint) = hint {
        return nodes.values().find_map(|node| {
            (node.source_file == file && node.label == hint && node.callable_class)
                .then(|| node.id.clone())
        });
    }
    None
}

fn field_type(nodes: &HashMap<String, Node>, class_id: &str, field: &str) -> Option<String> {
    nodes.get(class_id).and_then(|node| {
        node.metadata
            .as_ref()?
            .get("_ts_fields")?
            .get(field)?
            .as_str()
            .map(str::to_owned)
    })
}

fn visible_type(
    id: &str,
    caller_file: Option<&String>,
    file_of: &HashMap<String, String>,
    imported: &HashMap<String, HashSet<String>>,
) -> bool {
    let Some(caller_file) = caller_file else {
        return false;
    };
    let type_file = file_of.get(id);
    if type_file == Some(caller_file) {
        return true;
    }
    imported
        .get(caller_file)
        .is_some_and(|set| set.contains(id) || type_file.is_some_and(|file| set.contains(file)))
}

fn file_of_nodes(corpus: &FileExtraction) -> HashMap<String, String> {
    let mut file_of = HashMap::new();
    for edge in corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
    {
        file_of.insert(edge.target.clone(), edge.source.clone());
    }
    for edge in corpus.edges.iter().filter(|edge| edge.relation == "method") {
        if let Some(owner_file) = file_of.get(&edge.source).cloned() {
            file_of.entry(edge.target.clone()).or_insert(owner_file);
        }
    }
    let files: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && node.label == crate::resolve::paths::file_name(&node.source_file)
        })
        .map(|node| (node.id.as_str(), node.source_file.as_str()))
        .collect();
    let mut resolved = HashMap::new();
    for node in &corpus.nodes {
        let mut current = file_of.get(&node.id).cloned();
        let mut guard = HashSet::new();
        while let Some(id) = current.clone() {
            if !guard.insert(id.clone()) {
                break;
            }
            if let Some(file) = files.get(id.as_str()) {
                resolved.insert(node.id.clone(), (*file).to_owned());
                break;
            }
            current = file_of.get(&id).cloned();
        }
        if !node.source_file.is_empty() {
            resolved
                .entry(node.id.clone())
                .or_insert_with(|| node.source_file.clone());
        }
    }
    resolved
}

fn method_index(
    corpus: &FileExtraction,
    nodes: &HashMap<String, Node>,
) -> HashMap<(String, String), String> {
    let mut methods = HashMap::new();
    for edge in corpus.edges.iter().filter(|edge| edge.relation == "method") {
        if let Some(node) = nodes.get(&edge.target) {
            let name = node
                .label
                .trim_end_matches("()")
                .trim_start_matches('.')
                .to_owned();
            methods.insert((edge.source.clone(), name), edge.target.clone());
        }
    }
    methods
}

fn type_index(
    corpus: &FileExtraction,
    nodes: &HashMap<String, Node>,
) -> HashMap<String, Vec<String>> {
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut types: HashMap<String, Vec<String>> = HashMap::new();
    for node in nodes.values() {
        if node.callable_class && contained.contains(node.id.as_str()) {
            types
                .entry(normalize_key(&node.label))
                .or_default()
                .push(node.id.clone());
        }
    }
    types
}

fn import_sets(corpus: &FileExtraction) -> HashMap<String, HashSet<String>> {
    let node_file: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.source_file.as_str()))
        .collect();
    let file_ids: HashMap<&str, &str> = corpus
        .nodes
        .iter()
        .filter(|node| {
            !node.source_file.is_empty()
                && node.label == crate::resolve::paths::file_name(&node.source_file)
        })
        .map(|node| (node.id.as_str(), node.source_file.as_str()))
        .collect();
    let mut imported: HashMap<String, HashSet<String>> = HashMap::new();
    for edge in &corpus.edges {
        if !matches!(edge.relation.as_str(), "imports" | "imports_from") {
            continue;
        }
        let Some(source_file) = file_ids
            .get(edge.source.as_str())
            .copied()
            .or_else(|| node_file.get(edge.source.as_str()).copied())
        else {
            continue;
        };
        imported
            .entry(source_file.to_owned())
            .or_default()
            .insert(edge.target.clone());
        if let Some(target_file) = node_file.get(edge.target.as_str())
            && !target_file.is_empty()
        {
            imported
                .entry(source_file.to_owned())
                .or_default()
                .insert((*target_file).to_owned());
        }
    }
    imported
}

fn normalize_key(label: &str) -> String {
    label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
