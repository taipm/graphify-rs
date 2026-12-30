// Ported from graphify/extract.py:6661-6742 and graphify/extract.py:6743-6791

use std::collections::{HashMap, HashSet};

use crate::schema::FileExtraction;

pub struct TypeIndex {
    node_label: HashMap<String, String>,
    top_level: HashMap<String, Vec<String>>,
    parents: HashMap<String, String>,
    nested: HashMap<(String, String), Vec<String>>,
    methods: HashMap<(String, String), String>,
    exact: HashMap<(String, String), Vec<String>>,
}

impl TypeIndex {
    pub fn new(corpus: &FileExtraction) -> Self {
        let contained: HashSet<&str> = corpus
            .edges
            .iter()
            .filter(|edge| edge.relation.as_ref() == "contains")
            .map(|edge| edge.target.as_ref())
            .collect();
        let mut node_label = HashMap::new();
        let mut type_ids = HashSet::new();
        let mut top_level: HashMap<String, Vec<String>> = HashMap::new();
        for node in &corpus.nodes {
            node_label.insert(node.id.to_string(), node.label.to_string());
            if node.source_file.ends_with(".swift")
                && contained.contains(node.id.as_ref())
                && type_like(node)
            {
                type_ids.insert(node.id.to_string());
                let path = node
                    .metadata
                    .as_ref()
                    .and_then(|metadata| metadata.get("type_path"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(node.label.as_ref());
                if !path.contains('.') {
                    top_level
                        .entry(fold(&node.label))
                        .or_default()
                        .push(node.id.to_string());
                }
            }
        }
        let mut parents = HashMap::new();
        let mut nested: HashMap<(String, String), Vec<String>> = HashMap::new();
        let mut methods = HashMap::new();
        let mut exact: HashMap<(String, String), Vec<String>> = HashMap::new();
        for edge in &corpus.edges {
            if edge.relation.as_ref() == "contains"
                && type_ids.contains(edge.source.as_ref())
                && type_ids.contains(edge.target.as_ref())
            {
                parents.insert(edge.target.to_string(), edge.source.to_string());
                if let Some(label) = node_label.get(edge.target.as_ref()) {
                    nested
                        .entry((edge.source.to_string(), fold(label)))
                        .or_default()
                        .push(edge.target.to_string());
                }
            } else if edge.relation.as_ref() == "method" {
                parents.insert(edge.target.to_string(), edge.source.to_string());
                if let Some(label) = node_label.get(edge.target.as_ref()) {
                    methods.insert(
                        (edge.source.to_string(), fold(label)),
                        edge.target.to_string(),
                    );
                    let name = label.trim_end_matches("()").trim_start_matches('.');
                    exact
                        .entry((edge.source.to_string(), name.to_owned()))
                        .or_default()
                        .push(edge.target.to_string());
                }
            }
        }
        Self {
            node_label,
            top_level,
            parents,
            nested,
            methods,
            exact,
        }
    }

    pub fn scoped(&self, name: &str, caller: &str) -> Vec<String> {
        if let Some((first, rest)) = name.split_once('.') {
            let mut definitions = self.scoped(first, caller);
            for segment in rest.split('.') {
                let [owner] = definitions.as_slice() else {
                    return Vec::new();
                };
                definitions = self
                    .nested
                    .get(&(owner.clone(), fold(segment)))
                    .cloned()
                    .unwrap_or_default();
                definitions.sort();
                definitions.dedup();
            }
            return definitions;
        }
        let mut scope = self.parents.get(caller).cloned();
        let mut seen = HashSet::new();
        while let Some(current) = scope {
            if !seen.insert(current.clone()) {
                break;
            }
            if let Some(found) = self.nested.get(&(current.clone(), fold(name))) {
                let mut found = found.clone();
                found.sort();
                found.dedup();
                return found;
            }
            if self
                .node_label
                .get(&current)
                .is_some_and(|label| fold(label) == fold(name))
            {
                return vec![current];
            }
            scope = self.parents.get(&current).cloned();
        }
        self.top_level.get(&fold(name)).cloned().unwrap_or_default()
    }

    pub fn member(&self, type_id: &str, name: &str) -> Option<String> {
        if let Some(exact) = self.exact.get(&(type_id.to_owned(), name.to_owned())) {
            let mut ids = exact.clone();
            ids.sort();
            ids.dedup();
            if let [only] = ids.as_slice() {
                return Some(only.clone());
            }
        }
        self.methods.get(&(type_id.to_owned(), fold(name))).cloned()
    }
}

fn type_like(node: &crate::schema::Node) -> bool {
    let label = node.label.trim();
    !label.is_empty()
        && !label.ends_with(')')
        && !label.starts_with('.')
        && !label.contains('.')
        && node.node_type.as_deref() != Some("namespace")
}

pub fn fold(label: &str) -> String {
    label
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn fold_factories(corpus: &mut FileExtraction) {
    let index = TypeIndex::new(corpus);
    let mut returns: HashMap<String, HashSet<String>> = HashMap::new();
    for edge in &corpus.edges {
        if edge.relation.as_ref() == "references"
            && edge.context.as_deref() == Some("return_type")
            && edge
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.get("swift_plain_return"))
                .and_then(serde_json::Value::as_bool)
                == Some(true)
        {
            returns
                .entry(edge.source.to_string())
                .or_default()
                .insert(edge.target.to_string());
        }
    }
    let labels: HashMap<String, String> = corpus
        .nodes
        .iter()
        .map(|node| (node.id.to_string(), node.label.to_string()))
        .collect();
    let pending = corpus.swift_factories.clone();
    for (key, (factory_type, factory_method)) in pending {
        let Some((path, receiver)) = key.split_once('\u{1f}') else {
            continue;
        };
        if crate::builtins::LANGUAGE_GLOBALS.contains(&factory_type.as_ref()) {
            continue;
        }
        let definitions = index
            .top_level
            .get(&fold(&factory_type))
            .cloned()
            .unwrap_or_default();
        let [factory] = definitions.as_slice() else {
            continue;
        };
        let Some(method) = index.member(factory, &factory_method) else {
            continue;
        };
        let Some(targets) = returns.get(&method) else {
            continue;
        };
        let found: Vec<&String> = targets.iter().collect();
        let [target] = found.as_slice() else {
            continue;
        };
        let Some(label) = labels.get(*target) else {
            continue;
        };
        if label.is_empty() || crate::builtins::LANGUAGE_GLOBALS.contains(&label.as_ref()) {
            continue;
        }
        if index.top_level.get(&fold(label)).map(Vec::len) != Some(1) {
            continue;
        }
        corpus
            .swift_types
            .entry(format!("{path}\u{1f}{receiver}"))
            .or_insert_with(|| label.clone());
    }
}
