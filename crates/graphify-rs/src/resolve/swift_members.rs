// Ported from graphify/extract.py:6636-6859

use std::collections::{HashMap, HashSet};

use crate::builtins::LANGUAGE_GLOBALS;
use crate::schema::{Confidence, Edge, FileExtraction, Node};

pub fn resolve(corpus: &mut FileExtraction) {
    let mut tables = type_tables(corpus);
    apply_factories(corpus, &mut tables);
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let node_by_id: HashMap<&str, &Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut type_defs: HashMap<String, Vec<String>> = HashMap::new();
    let mut top_level: HashMap<String, Vec<String>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.to_ascii_lowercase().ends_with(".swift")
            && contained.contains(node.id.as_str())
            && type_like(node)
        {
            type_defs
                .entry(fold(&node.label))
                .or_default()
                .push(node.id.clone());
            let path = node
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.get("type_path"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or(&node.label);
            if !path.contains('.') {
                top_level
                    .entry(fold(&node.label))
                    .or_default()
                    .push(node.id.clone());
            }
        }
    }
    let type_ids: HashSet<&str> = type_defs.values().flatten().map(String::as_str).collect();
    let mut parents: HashMap<String, String> = HashMap::new();
    let mut nested: HashMap<(String, String), HashSet<String>> = HashMap::new();
    for edge in &corpus.edges {
        if !type_ids.contains(edge.source.as_str()) {
            continue;
        }
        if edge.relation == "contains" && type_ids.contains(edge.target.as_str()) {
            parents.insert(edge.target.clone(), edge.source.clone());
            if let Some(child) = node_by_id.get(edge.target.as_str()) {
                nested
                    .entry((edge.source.clone(), fold(&child.label)))
                    .or_default()
                    .insert(edge.target.clone());
            }
        } else if edge.relation == "method" {
            parents.insert(edge.target.clone(), edge.source.clone());
        }
    }
    let mut method_index: HashMap<(String, String), String> = HashMap::new();
    let mut exact_methods: HashMap<(String, String), HashSet<String>> = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation != "method" {
            continue;
        }
        let Some(target) = node_by_id.get(edge.target.as_str()) else {
            continue;
        };
        method_index.insert(
            (edge.source.clone(), fold(&target.label)),
            edge.target.clone(),
        );
        exact_methods
            .entry((
                edge.source.clone(),
                target
                    .label
                    .strip_suffix("()")
                    .unwrap_or(&target.label)
                    .trim_start_matches('.')
                    .to_owned(),
            ))
            .or_default()
            .insert(edge.target.clone());
    }
    let mut existing: HashSet<(String, String)> = corpus
        .edges
        .iter()
        .map(|edge| (edge.source.clone(), edge.target.clone()))
        .collect();
    let raw_calls = corpus.raw_calls.clone();
    for raw in raw_calls {
        if !raw.is_member_call || !raw.source_file.to_ascii_lowercase().ends_with(".swift") {
            continue;
        }
        let (Some(receiver), callee, caller) = (
            raw.receiver.as_deref(),
            raw.callee.as_str(),
            raw.caller_nid.as_str(),
        ) else {
            continue;
        };
        if receiver.is_empty() || callee.is_empty() || caller.is_empty() {
            continue;
        }
        let (type_name, type_qualified) = if receiver.chars().next().is_some_and(char::is_uppercase)
        {
            (receiver.to_owned(), true)
        } else if let Some(found) = tables
            .get(&raw.source_file)
            .and_then(|table| table.get(receiver))
        {
            (found.clone(), false)
        } else {
            continue;
        };
        if LANGUAGE_GLOBALS.contains(&type_name.as_str()) {
            continue;
        }
        let defs = scoped_types(
            &type_name,
            caller,
            &parents,
            &nested,
            &top_level,
            &node_by_id,
        );
        if defs.len() != 1 {
            continue;
        }
        let type_nid = &defs[0];
        let method = member(type_nid, callee, &exact_methods, &method_index);
        let (target, relation) = match method {
            Some(method) => (method, "calls"),
            None => (type_nid.clone(), "references"),
        };
        if target == caller || !existing.insert((caller.to_owned(), target.clone())) {
            continue;
        }
        corpus.edges.push(Edge {
            source: caller.to_owned(),
            target,
            relation: relation.to_owned(),
            context: Some("call".to_owned()),
            confidence: if type_qualified {
                Confidence::Extracted
            } else {
                Confidence::Inferred
            },
            confidence_score: Some(if type_qualified { 1.0 } else { 0.85 }),
            source_file: raw.source_file,
            source_location: raw.source_location,
            weight: Some(1.0),
            ..Edge::default()
        });
    }
}

fn type_tables(corpus: &FileExtraction) -> HashMap<String, HashMap<String, String>> {
    let mut tables = HashMap::new();
    for node in &corpus.nodes {
        let Some(metadata) = &node.metadata else {
            continue;
        };
        let Some(table) = metadata.get("swift_type_table") else {
            continue;
        };
        if let Ok(parsed) = serde_json::from_value::<HashMap<String, String>>(table.clone()) {
            tables.insert(node.source_file.clone(), parsed);
        }
    }
    tables
}

fn apply_factories(corpus: &FileExtraction, tables: &mut HashMap<String, HashMap<String, String>>) {
    let mut returns: HashMap<&str, HashSet<&str>> = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation == "references"
            && edge.context.as_deref() == Some("return_type")
            && edge
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.get("swift_plain_return"))
                .and_then(serde_json::Value::as_bool)
                == Some(true)
        {
            returns
                .entry(edge.source.as_str())
                .or_default()
                .insert(edge.target.as_str());
        }
    }
    let node_by_id: HashMap<&str, &Node> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let contained: HashSet<&str> = corpus
        .edges
        .iter()
        .filter(|edge| edge.relation == "contains")
        .map(|edge| edge.target.as_str())
        .collect();
    let mut type_defs: HashMap<String, Vec<&str>> = HashMap::new();
    for node in &corpus.nodes {
        if node.source_file.to_ascii_lowercase().ends_with(".swift")
            && contained.contains(node.id.as_str())
            && type_like(node)
        {
            type_defs
                .entry(fold(&node.label))
                .or_default()
                .push(node.id.as_str());
        }
    }
    let mut methods: HashMap<(&str, String), HashSet<&str>> = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation != "method" {
            continue;
        }
        let Some(target) = node_by_id.get(edge.target.as_str()) else {
            continue;
        };
        methods
            .entry((
                edge.source.as_str(),
                target
                    .label
                    .strip_suffix("()")
                    .unwrap_or(&target.label)
                    .trim_start_matches('.')
                    .to_owned(),
            ))
            .or_default()
            .insert(edge.target.as_str());
    }
    for node in &corpus.nodes {
        let Some(factory) = node
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.get("swift_factory"))
        else {
            continue;
        };
        let Ok(pending) = serde_json::from_value::<HashMap<String, Vec<String>>>(factory.clone())
        else {
            continue;
        };
        let table = tables.entry(node.source_file.clone()).or_default();
        for (receiver, bind) in pending {
            let [factory_type, factory_method] = bind.as_slice() else {
                continue;
            };
            if LANGUAGE_GLOBALS.contains(&factory_type.as_str()) {
                continue;
            }
            let Some(defs) = type_defs
                .get(&fold(factory_type))
                .filter(|defs| defs.len() == 1)
            else {
                continue;
            };
            let Some(method_ids) = methods.get(&(defs[0], factory_method.clone())) else {
                continue;
            };
            if method_ids.len() != 1 {
                continue;
            }
            let Some(method_nid) = method_ids.iter().next() else {
                continue;
            };
            let Some(targets) = returns.get(method_nid).filter(|targets| targets.len() == 1) else {
                continue;
            };
            let Some(target) = targets.iter().next() else {
                continue;
            };
            let Some(ret) = node_by_id.get(*target) else {
                continue;
            };
            if ret.label.is_empty() || LANGUAGE_GLOBALS.contains(&ret.label.as_str()) {
                continue;
            }
            if type_defs
                .get(&fold(&ret.label))
                .is_none_or(|defs| defs.len() != 1)
            {
                continue;
            }
            table.entry(receiver).or_insert_with(|| ret.label.clone());
        }
    }
}

fn scoped_types(
    name: &str,
    caller: &str,
    parents: &HashMap<String, String>,
    nested: &HashMap<(String, String), HashSet<String>>,
    top_level: &HashMap<String, Vec<String>>,
    nodes: &HashMap<&str, &Node>,
) -> Vec<String> {
    if let Some((first, rest)) = name.split_once('.') {
        let mut defs = scoped_types(first, caller, parents, nested, top_level, nodes);
        for segment in rest.split('.') {
            if defs.len() != 1 {
                return Vec::new();
            }
            let mut next: Vec<String> = nested
                .get(&(defs[0].clone(), fold(segment)))
                .map(|ids| ids.iter().cloned().collect())
                .unwrap_or_default();
            next.sort();
            defs = next;
        }
        return defs;
    }
    let mut scope = parents.get(caller).cloned();
    let mut seen = HashSet::new();
    while let Some(current) = scope {
        if !seen.insert(current.clone()) {
            break;
        }
        if let Some(found) = nested.get(&(current.clone(), fold(name))) {
            let mut ids: Vec<String> = found.iter().cloned().collect();
            ids.sort();
            return ids;
        }
        if nodes
            .get(current.as_str())
            .is_some_and(|node| fold(&node.label) == fold(name))
        {
            return vec![current];
        }
        scope = parents.get(&current).cloned();
    }
    top_level.get(&fold(name)).cloned().unwrap_or_default()
}

fn member(
    type_nid: &str,
    name: &str,
    exact: &HashMap<(String, String), HashSet<String>>,
    folded: &HashMap<(String, String), String>,
) -> Option<String> {
    if let Some(ids) = exact.get(&(type_nid.to_owned(), name.to_owned()))
        && ids.len() == 1
    {
        return ids.iter().next().cloned();
    }
    folded.get(&(type_nid.to_owned(), fold(name))).cloned()
}

fn fold(label: &str) -> String {
    label
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect()
}

fn type_like(node: &Node) -> bool {
    let label = node.label.trim();
    !label.is_empty()
        && !label.ends_with(')')
        && !label.starts_with('.')
        && !label.contains('.')
        && node.file_type == crate::schema::FileType::Code
}
