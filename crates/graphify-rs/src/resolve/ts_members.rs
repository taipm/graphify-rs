// Ported from graphify/extract.py:7501-7600 and graphify/extract.py:7660-7750

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rayon::prelude::*;

use crate::schema::{Confidence, Edge, FileExtraction};
use crate::typescript::is_js_ts;

pub fn resolve(root: &Path, corpus: &mut FileExtraction) {
    let pending: Vec<_> = corpus
        .raw_calls
        .iter()
        .filter(|call| is_js_ts(&call.source_file) && call.is_member_call)
        .cloned()
        .collect();
    corpus
        .raw_calls
        .retain(|call| !(is_js_ts(&call.source_file) && call.is_member_call));
    let index = MemberIndex::new(root, corpus, &pending);
    let extra: Vec<Edge> = pending
        .par_iter()
        .filter_map(|call| resolve_member(&index, call))
        .collect();
    corpus.edges.extend(extra);
}

fn resolve_member(index: &MemberIndex, call: &crate::schema::RawCall) -> Option<Edge> {
    crate::resolve::ts_ops::bump(1);
    if call.receiver.as_deref() == Some("this")
        && let Some(owner) = index.method_owner.get(call.caller_nid.as_ref())
        && let Some(target) = index.inherited_method(owner, &call.callee)
    {
        return Some(member_edge(call, &target, Confidence::Extracted));
    }
    if call.receiver.as_deref() == Some("super")
        && let Some(owner) = call.receiver_type.as_deref()
        && let Some(base) = index.heritage.get(owner)
        && let Some(target) = index
            .shared
            .methods
            .get(&(base.clone(), call.callee.to_string()))
    {
        return Some(member_edge(call, target, Confidence::Extracted));
    }
    if let Some(receiver) = call.receiver.as_deref()
        && receiver.chars().next().is_some_and(char::is_uppercase)
        && let Some(class_id) = index
            .class_in_file(&call.source_file, receiver)
            .or_else(|| index.unique_class(receiver))
        && let Some(target) = index
            .shared
            .methods
            .get(&(class_id, call.callee.to_string()))
    {
        return Some(member_edge(call, target, Confidence::Extracted));
    }
    if let Some(receiver) = call.receiver.as_deref()
        && let Some(target) = index.namespace_member(&call.source_file, receiver, &call.callee)
    {
        return Some(member_edge(call, &target, Confidence::Extracted));
    }
    if index.typed_scope(call)
        && let Some(type_name) = call.receiver_type.as_deref()
        && let Some(type_id) = index.receiver_type_id(call, type_name)
        && let Some(target) = index
            .shared
            .methods
            .get(&(type_id, call.callee.to_string()))
    {
        return Some(member_edge(call, target, Confidence::Inferred));
    }
    None
}

struct MemberIndex {
    shared: std::sync::Arc<crate::resolve::ts_resolve_index::TsResolveIndex>,
    method_owner: HashMap<String, String>,
    heritage: HashMap<String, String>,
    classes_by_file: HashMap<(String, String), String>,
    class_file: HashMap<String, String>,
    classes_by_name: HashMap<String, Vec<String>>,
    contains_parent: HashMap<String, String>,
    file_nodes: HashMap<String, String>,
    imported_symbols: HashSet<(String, String)>,
    imported_files: HashMap<String, HashSet<String>>,
    namespaces: HashMap<(String, String), String>,
    properties: crate::resolve::ts_props::PropertyIndex,
}

impl MemberIndex {
    fn new(root: &Path, corpus: &FileExtraction, pending: &[crate::schema::RawCall]) -> Self {
        let shared = crate::resolve::ts_resolve_index::current(corpus);
        let labels: HashMap<&str, (&str, &str, bool, bool)> = shared
            .nodes
            .iter()
            .map(|(id, node)| {
                (
                    id.as_ref(),
                    (
                        node.label.as_ref(),
                        node.file.as_ref(),
                        node.callable,
                        node.callable_class,
                    ),
                )
            })
            .collect();
        let mut method_owner = HashMap::new();
        let mut heritage = HashMap::new();
        let mut contains_parent = HashMap::new();
        let mut imported_symbols = HashSet::new();
        let mut imported_files: HashMap<String, HashSet<String>> = HashMap::new();
        crate::resolve::ts_ops::bump(corpus.edges.len() as u64);
        for edge in &corpus.edges {
            match edge.relation.as_ref() {
                "method" => {
                    method_owner.insert(edge.target.to_string(), edge.source.to_string());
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
                    if let Some(node) = shared.node(edge.target.as_ref()) {
                        imported_files
                            .entry(edge.source_file.to_string())
                            .or_default()
                            .insert(node.file.to_string());
                    }
                    let _ = shared.imports.get(edge.source_file.as_ref());
                }
                "imports_from" => {
                    if let Some((label, file, _, _)) = labels.get(edge.target.as_ref())
                        && *label == file_label(file)
                    {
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
        }
        Self {
            shared,
            method_owner,
            heritage,
            classes_by_file,
            class_file,
            classes_by_name,
            contains_parent,
            file_nodes,
            imported_symbols,
            imported_files,
            namespaces: namespace_imports(),
            properties: crate::resolve::ts_props::PropertyIndex::new(root, corpus, pending),
        }
    }

    fn receiver_type_id(&self, call: &crate::schema::RawCall, type_name: &str) -> Option<String> {
        let receiver = call.receiver.as_deref().unwrap_or("");
        if receiver.contains('.') && !receiver.starts_with("this.") {
            let walked = self
                .properties
                .walk(&call.source_file, type_name, receiver)?;
            return self.visible_type(&call.source_file, type_label(self, &walked).as_deref()?);
        }
        if receiver.starts_with("this.") && receiver.matches('.').count() > 1 {
            let walked = self
                .properties
                .walk(&call.source_file, type_name, receiver)?;
            return self.visible_type(&call.source_file, type_label(self, &walked).as_deref()?);
        }
        self.visible_type(&call.source_file, type_name)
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
            if let Some(target) = self
                .shared
                .methods
                .get(&(current.clone(), callee.to_owned()))
            {
                return Some(target.to_string());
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
        let imported = self
            .namespaces
            .get(&(path.to_owned(), receiver.to_owned()))?;
        let imported = std::slice::from_ref(imported);
        let mut matches = Vec::new();
        let mut seen = HashSet::new();
        for file in imported {
            if !seen.insert(file.as_str()) {
                continue;
            }
            crate::resolve::ts_ops::bump(1);
            for id in self.shared.ids_in_file(file, callee) {
                if self
                    .shared
                    .node(id)
                    .is_some_and(|node| node.callable && !node.label.starts_with('.'))
                {
                    matches.push(id.to_string());
                }
            }
        }
        match matches.as_slice() {
            [id] => Some(id.clone()),
            _ => None,
        }
    }
}

type NamespaceMap = HashMap<(u64, String, String), String>;

static NAMESPACES: std::sync::LazyLock<std::sync::Mutex<NamespaceMap>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

fn namespaces() -> std::sync::MutexGuard<'static, NamespaceMap> {
    match NAMESPACES.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) fn remember_namespace(path: &str, local: &str, module: &str) {
    let generation = crate::resolve::ts_parse::generation();
    namespaces().insert(
        (generation, path.to_owned(), local.to_owned()),
        module.to_owned(),
    );
}

fn namespace_imports() -> HashMap<(String, String), String> {
    let generation = crate::resolve::ts_parse::generation();
    namespaces()
        .iter()
        .filter(|((found, _, _), _)| *found == generation)
        .map(|((_, path, local), module)| ((path.clone(), local.clone()), module.clone()))
        .collect()
}

fn type_label(index: &MemberIndex, id: &str) -> Option<String> {
    index.shared.node(id).map(|node| node.label.to_string())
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
