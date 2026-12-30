use std::collections::{HashMap, HashSet};
use std::path::Path;

use rayon::prelude::*;

use crate::schema::{Confidence, Edge, FileExtraction, RawCall};
use crate::typescript::paths::resolve_specifier;

pub(super) struct CallIndex {
    constructors: HashMap<String, String>,
    file_ids: HashMap<String, String>,
    pub(super) file_nodes: HashSet<String>,
    imports_from: HashMap<String, HashSet<String>>,
}

impl CallIndex {
    pub(super) fn new(corpus: &FileExtraction) -> Self {
        let labels: HashMap<&str, &str> = corpus
            .nodes
            .iter()
            .map(|node| (node.id.as_ref(), node.label.as_ref()))
            .collect();
        let shared = crate::resolve::ts_resolve_index::current(corpus);
        let mut constructors = HashMap::new();
        let mut imports_from: HashMap<String, HashSet<String>> = HashMap::new();
        for ((owner, member), target) in &shared.methods {
            crate::resolve::ts_ops::bump(1);
            if member == "constructor" {
                constructors.insert(owner.clone(), target.clone());
            }
        }
        crate::resolve::ts_ops::bump(shared.call_imports.len() as u64);
        for (source, target) in &shared.call_imports {
            imports_from
                .entry(source.to_string())
                .or_default()
                .insert(target.to_string());
        }
        let _ = (labels, corpus);
        let mut file_ids = HashMap::new();
        let mut file_nodes = HashSet::new();
        for node in &corpus.nodes {
            if node.label == file_name(&node.source_file).into() {
                file_ids.insert(node.source_file.to_string(), node.id.to_string());
                file_nodes.insert(node.id.to_string());
            }
        }
        Self {
            constructors,
            file_ids,
            file_nodes,
            imports_from,
        }
    }

    pub(super) fn file_imported(&self, from: &str, to: &str) -> bool {
        let Some(from_id) = self.file_ids.get(from) else {
            return false;
        };
        let Some(to_id) = self.file_ids.get(to) else {
            return false;
        };
        self.imports_from
            .get(from_id)
            .is_some_and(|targets| targets.contains(to_id))
    }

    pub(super) fn constructor_id(&self, class_id: &str) -> Option<&str> {
        self.constructors.get(class_id).map(String::as_str)
    }
}

pub(super) fn local_imports(
    root: &Path,
    corpus: &FileExtraction,
) -> HashMap<(String, String), String> {
    let exports = crate::resolve::ts_imports::exports(root, corpus);
    let files = crate::resolve::ts_imports::js_files(corpus);
    let generation = crate::resolve::ts_parse::generation();
    let lookup = crate::resolve::ts_lookup::snapshot(corpus, &exports);
    let index = crate::resolve::ts_resolve_index::current(corpus);
    let chunks: Vec<Vec<((String, String), String)>> = files
        .par_iter()
        .map(|path| {
            crate::resolve::ts_parse::enter(generation);
            local_imports_in_file(root, &exports, lookup.as_ref(), index.as_ref(), path)
        })
        .collect();
    let mut locals = HashMap::new();
    for chunk in chunks {
        locals.extend(chunk);
    }
    locals
}

fn local_imports_in_file(
    root: &Path,
    exports: &HashMap<(String, String), String>,
    lookup: &crate::resolve::ts_lookup::Lookup,
    index: &crate::resolve::ts_resolve_index::TsResolveIndex,
    path: &str,
) -> Vec<((String, String), String)> {
    let mut found = Vec::new();
    let Some(source) = crate::resolve::ts_parse::read_source(root, path) else {
        return found;
    };
    let Some(tree) = crate::resolve::ts_parse::parse(path, &source) else {
        return found;
    };
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.kind() == "import_statement"
            && let Some(raw) = crate::resolve::ts_parse::module_of(node, &source)
            && let Some(module) = resolve_specifier(root, path, &raw)
        {
            for (imported, local) in
                crate::resolve::ts_parse::named_pairs(node, &source, "import_specifier")
            {
                if let Some(id) = crate::resolve::ts_imports::lookup_export_ci(
                    exports, lookup, index, &module, &imported,
                ) {
                    found.push(((path.to_owned(), local), id));
                }
            }
        }
        for child in crate::syntax::children(node) {
            stack.push(child);
        }
    }
    found
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(super) fn import_index(corpus: &FileExtraction) -> HashMap<String, HashSet<String>> {
    let index = crate::resolve::ts_resolve_index::current(corpus);
    crate::resolve::ts_ops::bump(index.in_edges.len() as u64);
    let mut imports: HashMap<String, HashSet<String>> = HashMap::new();
    for slots in index.out_edges.values() {
        crate::resolve::ts_ops::bump(slots.len() as u64);
        for &slot in slots {
            let edge = &corpus.edges[slot];
            if edge.relation.as_ref() == "imports" || edge.relation.as_ref() == "re_exports" {
                imports
                    .entry(edge.source_file.to_string())
                    .or_default()
                    .insert(edge.target.to_string());
            }
        }
    }
    imports
}

pub(super) fn imported(
    imports: &HashMap<String, HashSet<String>>,
    file: &str,
    target: &str,
) -> bool {
    imports
        .get(file)
        .is_some_and(|targets| targets.contains(target))
}

pub(super) fn call_edge(call: &RawCall, target: &str, confidence: Confidence) -> Edge {
    Edge {
        source: call.caller_nid.to_string().into(),
        target: target.to_owned().into(),
        relation: "calls".to_owned().into(),
        context: Some(
            call.context
                .clone()
                .filter(|context| context == "method")
                .unwrap_or_else(|| "call".to_owned()),
        ),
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
