// Ported from graphify/extract.py:7501-7600 and graphify/extract.py:7660-7750

use std::collections::{HashMap, HashSet};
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
    let index = MemberIndex::new(corpus);
    let mut extra = Vec::new();
    for call in pending {
        crate::resolve::ts_ops::bump(1);
        if call.receiver.as_deref() == Some("this")
            && let Some(owner) = index.method_owner.get(call.caller_nid.as_ref())
            && let Some(target) = index.inherited_method(owner, &call.callee)
        {
            extra.push(member_edge(&call, &target, Confidence::Extracted));
            continue;
        }
        if call.receiver.as_deref() == Some("super")
            && let Some(owner) = call.receiver_type.as_deref()
            && let Some(base) = index.heritage.get(owner)
            && let Some(target) = index.methods.get(&(base.clone(), call.callee.to_string()))
        {
            extra.push(member_edge(&call, target, Confidence::Extracted));
            continue;
        }
        if let Some(receiver) = call.receiver.as_deref()
            && receiver.chars().next().is_some_and(char::is_uppercase)
            && let Some(class_id) = index
                .class_in_file(&call.source_file, receiver)
                .or_else(|| index.unique_class(receiver))
            && let Some(target) = index.methods.get(&(class_id, call.callee.to_string()))
        {
            extra.push(member_edge(&call, target, Confidence::Extracted));
            continue;
        }
        if let Some(receiver) = call.receiver.as_deref()
            && let Some(target) = index.namespace_member(&call.source_file, receiver, &call.callee)
        {
            extra.push(member_edge(&call, &target, Confidence::Extracted));
            continue;
        }
        if index.typed_scope(&call)
            && let Some(type_name) = call.receiver_type.as_deref()
            && let Some(type_id) = index.visible_type(&call.source_file, type_name)
            && let Some(target) = index.methods.get(&(type_id, call.callee.to_string()))
        {
            extra.push(member_edge(&call, target, Confidence::Inferred));
        }
    }
    corpus.edges.extend(extra);
}

struct MemberIndex {
    methods: HashMap<(String, String), String>,
    method_owner: HashMap<String, String>,
    heritage: HashMap<String, String>,
    classes_by_file: HashMap<(String, String), String>,
    class_file: HashMap<String, String>,
    classes_by_name: HashMap<String, Vec<String>>,
    contains_parent: HashMap<String, String>,
    file_nodes: HashMap<String, String>,
    imported_symbols: HashSet<(String, String)>,
    imported_files: HashMap<String, HashSet<String>>,
    file_imports: HashMap<String, Vec<String>>,
    nodes_by_file: HashMap<String, Vec<(String, String, bool)>>,
}

impl MemberIndex {
    fn new(corpus: &FileExtraction) -> Self {
        let labels: HashMap<&str, (&str, &str, bool, bool)> = corpus
            .nodes
            .iter()
            .map(|node| {
                (
                    node.id.as_ref(),
                    (
                        node.label.as_ref(),
                        node.source_file.as_ref(),
                        node.callable,
                        node.callable_class,
                    ),
                )
            })
            .collect();
        let mut methods = HashMap::new();
        let mut method_owner = HashMap::new();
        let mut heritage = HashMap::new();
        let mut contains_parent = HashMap::new();
        let mut imported_symbols = HashSet::new();
        let mut imported_files: HashMap<String, HashSet<String>> = HashMap::new();
        let mut file_imports: HashMap<String, Vec<String>> = HashMap::new();
        crate::resolve::ts_ops::bump(corpus.edges.len() as u64);
        for edge in &corpus.edges {
            match edge.relation.as_ref() {
                "method" => {
                    method_owner.insert(edge.target.to_string(), edge.source.to_string());
                    if let Some((label, _, _, _)) = labels.get(edge.target.as_ref()) {
                        let name = label.trim_end_matches("()").trim_start_matches('.');
                        methods.insert(
                            (edge.source.to_string(), name.to_owned()),
                            edge.target.to_string(),
                        );
                    }
                }
                "inherits" => {
                    heritage.insert(edge.source.to_string(), edge.target.to_string());
                }
                "contains" => {
                    contains_parent.insert(edge.target.to_string(), edge.source.to_string());
                }
                "imports" => {
                    imported_symbols
                        .insert((edge.source_file.to_string(), edge.target.to_string()));
                    if let Some((_, file, _, _)) = labels.get(edge.target.as_ref()) {
                        imported_files
                            .entry(edge.source_file.to_string())
                            .or_default()
                            .insert((*file).to_owned());
                    }
                }
                "imports_from" => {
                    if let Some((label, file, _, _)) = labels.get(edge.target.as_ref())
                        && *label == file_label(file)
                    {
                        file_imports
                            .entry(edge.source_file.to_string())
                            .or_default()
                            .push((*file).to_owned());
                        imported_files
                            .entry(edge.source_file.to_string())
                            .or_default()
                            .insert((*file).to_owned());
                    }
                }
                _ => {}
            }
        }
        let mut classes_by_file = HashMap::new();
        let mut class_file = HashMap::new();
        let mut classes_by_name: HashMap<String, Vec<String>> = HashMap::new();
        let mut file_nodes = HashMap::new();
        let mut nodes_by_file: HashMap<String, Vec<(String, String, bool)>> = HashMap::new();
        for node in &corpus.nodes {
            if node.label == file_label(&node.source_file).into() {
                file_nodes.insert(node.source_file.to_string(), node.id.to_string());
            }
            if node.callable_class && is_js_ts(&node.source_file) {
                classes_by_file.insert(
                    (node.source_file.to_string(), node.label.to_string()),
                    node.id.to_string(),
                );
                class_file.insert(node.id.to_string(), node.source_file.to_string());
                classes_by_name
                    .entry(node.label.to_string())
                    .or_default()
                    .push(node.id.to_string());
            }
            if is_js_ts(&node.source_file) {
                nodes_by_file
                    .entry(node.source_file.to_string())
                    .or_default()
                    .push((node.id.to_string(), node.label.to_string(), node.callable));
            }
        }
        Self {
            methods,
            method_owner,
            heritage,
            classes_by_file,
            class_file,
            classes_by_name,
            contains_parent,
            file_nodes,
            imported_symbols,
            imported_files,
            file_imports,
            nodes_by_file,
        }
    }

    fn class_in_file(&self, path: &str, name: &str) -> Option<String> {
        self.classes_by_file
            .get(&(path.to_owned(), name.to_owned()))
            .cloned()
    }

    fn unique_class(&self, name: &str) -> Option<String> {
        match self.classes_by_name.get(name).map(Vec::as_slice) {
            Some([id]) => Some(id.clone()),
            _ => None,
        }
    }

    fn inherited_method(&self, owner: &str, callee: &str) -> Option<String> {
        let mut current = owner.to_owned();
        for _ in 0..16 {
            crate::resolve::ts_ops::bump(1);
            if let Some(target) = self.methods.get(&(current.clone(), callee.to_owned())) {
                return Some(target.clone());
            }
            current = self.heritage.get(&current)?.clone();
        }
        None
    }

    fn typed_scope(&self, call: &crate::schema::RawCall) -> bool {
        if self.method_owner.contains_key(call.caller_nid.as_ref()) {
            return true;
        }
        self.contains_parent
            .get(call.caller_nid.as_ref())
            .is_some_and(|parent| self.file_nodes.get(call.source_file.as_ref()) == Some(parent))
    }

    fn visible_type(&self, path: &str, name: &str) -> Option<String> {
        let matches: Vec<&String> = self
            .classes_by_name
            .get(name)
            .into_iter()
            .flatten()
            .filter(|id| {
                self.classes_by_file
                    .get(&(path.to_owned(), name.to_owned()))
                    .is_some_and(|local| local == *id)
                    || self
                        .imported_symbols
                        .contains(&(path.to_owned(), (*id).clone()))
                    || self.class_file.get(*id).is_some_and(|file| {
                        self.imported_files
                            .get(path)
                            .is_some_and(|files| files.contains(file))
                    })
            })
            .collect();
        match matches.as_slice() {
            [id] => Some((*id).clone()),
            _ => None,
        }
    }

    fn namespace_member(&self, path: &str, receiver: &str, callee: &str) -> Option<String> {
        let _ = receiver;
        let imported = self.file_imports.get(path)?;
        let mut matches = Vec::new();
        let mut seen = HashSet::new();
        for file in imported {
            if !seen.insert(file.as_str()) {
                continue;
            }
            let Some(nodes) = self.nodes_by_file.get(file) else {
                continue;
            };
            for (id, label, callable) in nodes {
                crate::resolve::ts_ops::bump(1);
                if *callable && !label.starts_with('.') && label.trim_end_matches("()") == callee {
                    matches.push(id.clone());
                }
            }
        }
        match matches.as_slice() {
            [id] => Some(id.clone()),
            _ => None,
        }
    }
}

fn file_label(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn member_edge(call: &crate::schema::RawCall, target: &str, confidence: Confidence) -> Edge {
    Edge {
        source: call.caller_nid.to_string().into(),
        target: target.to_owned().into(),
        relation: "calls".to_owned().into(),
        context: Some("call".to_owned()),
        confidence,
        confidence_score: Some(if confidence == Confidence::Inferred {
            0.85
        } else {
            1.0
        }),
        source_file: call.source_file.to_string().into(),
        source_location: call.source_location.clone(),
        weight: Some(1.0),
        ..Edge::default()
    }
}
