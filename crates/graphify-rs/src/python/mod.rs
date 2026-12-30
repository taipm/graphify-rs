// Ported from graphify/extract.py:1598-1610, graphify/extract.py:2500-2508
// and graphify/extractors/engine.py:11558-12063

mod calls;
mod definitions;
pub(crate) mod facts;
mod ids;
mod imports;
mod indirect;
mod items;
pub(crate) mod modules;
pub(crate) mod names;
mod properties;
mod rationale;
mod receiver;
mod scope;
mod shadow;
mod types;
mod typing;
mod unresolved;
mod use_facts;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tree_sitter::{Node, Parser};

use crate::grammars::Grammar;
use crate::ids::{DeclIdRegistry, file_stem, make_id};
use crate::python::ids::underscore_groups;
use crate::schema::{self, Confidence, Edge, FileExtraction};
use std::sync::Arc;

pub use names::{BUILTIN_NAMES, STDLIB_MODULES};

fn sha1_hex(text: &str) -> String {
    use sha1::{Digest, Sha1};
    Sha1::digest(text.as_bytes())
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

thread_local! {
    static PYTHON_PARSER: std::cell::RefCell<Parser> = std::cell::RefCell::new({
        let mut parser = Parser::new();
        let _ = parser.set_language(&Grammar::Python.into());
        parser
    });
}

pub fn extract(root: &Path, path: &str, source: &str) -> Result<FileExtraction, String> {
    let padded;
    let source = if source.is_empty() || source.ends_with('\n') {
        source
    } else {
        padded = format!("{source}\n");
        padded.as_str()
    };
    let tree = PYTHON_PARSER
        .with(|parser| parser.borrow_mut().parse(source, None))
        .ok_or_else(|| "the parser returned no syntax tree".to_owned())?;
    let tree_root = tree.root_node();
    let uses = use_facts::collect(tree_root, source);
    let mut extractor = Extractor::new(root, path, source, tree_root);
    extractor.walk(tree_root, None);
    extractor.record_aliases();
    extractor.index_labels();
    extractor.index_functions();
    let (call_edges, mut raw_calls) = calls::extract(&extractor);
    let (indirect_edges, indirect_raw) = indirect::extract(&extractor, &call_edges, &raw_calls);
    raw_calls.extend(indirect_raw);
    raw_calls.extend(properties::extract(&extractor));
    let Extractor {
        mut nodes,
        mut edges,
        ..
    } = extractor;
    edges.extend(call_edges);
    edges.extend(indirect_edges);
    let file_id = make_id(&[&file_stem(path)]);
    rationale::extract(path, source, tree_root, &file_id, &mut nodes, &mut edges);
    let mut python_unresolved = std::collections::HashMap::new();
    let unresolved = unresolved::collect(root, path, source, tree_root);
    if !unresolved.is_empty() {
        python_unresolved.insert(path.to_owned(), unresolved);
    }
    let mut python_uses = std::collections::HashMap::new();
    python_uses.insert(path.to_owned(), uses);
    Ok(FileExtraction {
        nodes,
        edges,
        raw_calls,
        python_unresolved,
        python_uses,
        ..FileExtraction::default()
    })
}

pub(super) struct Extractor<'t> {
    pub(super) root: &'t Path,
    pub(super) path: &'t str,
    pub(super) source: &'t str,
    pub(super) current: PathBuf,
    pub(super) stem: String,
    pub(super) file_id: String,
    pub(super) tree_root: Node<'t>,
    pub(super) annotations: crate::python::types::AnnotationNames<'t>,
    pub(super) collisions: HashMap<String, HashSet<String>>,
    pub(super) registry: DeclIdRegistry,
    pub(super) seen: HashSet<String>,
    pub(super) nodes: Vec<schema::Node>,
    pub(super) node_index: HashMap<String, usize>,
    pub(super) edges: Vec<Edge>,
    pub(super) classes: HashMap<String, String>,
    pub(super) free: HashMap<String, String>,
    pub(super) methods: HashMap<(String, String), String>,
    pub(super) callables: HashSet<String>,
    pub(super) lexical: HashMap<String, HashMap<String, String>>,
    pub(super) scope_parents: HashMap<String, String>,
    pub(super) bodies: Vec<(String, Node<'t>)>,
    pub(super) functions: HashMap<String, Node<'t>>,
    nested_labels: HashMap<String, String>,
    method_owners: HashMap<String, String>,
    import_bindings: HashMap<String, (String, String, bool)>,
    pub(super) aliases: HashMap<String, String>,
    local_cache: std::cell::RefCell<HashMap<String, HashSet<String>>>,
    scope_cache: std::cell::RefCell<crate::python::scope::ScopeCache>,
}

impl<'t> Extractor<'t> {
    fn new(root: &'t Path, path: &'t str, source: &'t str, tree_root: Node<'t>) -> Self {
        let stem = file_stem(path);
        let file_id = make_id(&[&stem]);
        let mut extractor = Self {
            root,
            path,
            source,
            current: root.join(path),
            collisions: underscore_groups(tree_root, source, &stem),
            registry: DeclIdRegistry::new(&[&file_id]),
            stem,
            file_id: file_id.clone(),
            tree_root,
            annotations: crate::python::types::AnnotationNames::new(tree_root, source),
            seen: HashSet::new(),
            nodes: Vec::new(),
            node_index: HashMap::new(),
            edges: Vec::new(),
            classes: HashMap::new(),
            free: HashMap::new(),
            methods: HashMap::new(),
            callables: HashSet::new(),
            lexical: HashMap::new(),
            scope_parents: HashMap::new(),
            bodies: Vec::new(),
            functions: HashMap::new(),
            nested_labels: HashMap::new(),
            method_owners: HashMap::new(),
            import_bindings: HashMap::new(),
            aliases: HashMap::new(),
            local_cache: std::cell::RefCell::new(HashMap::new()),
            scope_cache: std::cell::RefCell::new(crate::python::scope::ScopeCache::default()),
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        extractor.add_node(&file_id, name, 1);
        if source.is_empty()
            && let Some(node) = extractor.node_mut(&file_id)
        {
            node.source_location = None;
        }
        extractor
    }

    pub(super) fn add_node(&mut self, id: &str, label: &str, line: usize) {
        self.insert_node(schema::Node {
            id: Arc::from(id.to_owned()),
            label: Arc::from(label.to_owned()),
            source_file: Arc::from(self.path.to_owned()),
            source_location: Some(format!("L{line}")),
            ..schema::Node::default()
        });
    }

    fn add_function_node(&mut self, id: &str, label: &str, line: usize, _overload: bool) {
        self.add_node(id, label, line);
        if let Some(node) = self.node_mut(id) {
            node.callable = true;
        }
    }

    fn insert_node(&mut self, node: schema::Node) {
        if self.seen.insert(node.id.to_string()) {
            self.node_index
                .insert(node.id.to_string(), self.nodes.len());
            self.nodes.push(node);
        }
    }

    pub(super) fn node_mut(&mut self, id: &str) -> Option<&mut schema::Node> {
        let index = *self.node_index.get(id)?;
        self.nodes.get_mut(index)
    }

    pub(super) fn add_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        line: usize,
        context: Option<&str>,
    ) {
        self.edges.push(Edge {
            source: Arc::from(source.to_owned()),
            target: Arc::from(target.to_owned()),
            relation: Arc::from(relation.to_owned()),
            context: context.map(str::to_owned),
            source_file: Arc::from(self.path.to_owned()),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..Edge::default()
        });
    }

    pub(super) fn qualified(&mut self, name: &str, module: &str) -> String {
        let exact = format!("{module}.{name}");
        let digest = sha1_hex(&exact);
        let id = make_id(&["python_qualified", module, name, &digest]);
        self.insert_node(schema::Node {
            id: Arc::from(id.clone()),
            label: Arc::from(name.to_owned()),
            source_location: Some(String::new()),
            origin_file: Some(self.path.to_owned()),
            ..schema::Node::default()
        });
        id
    }

    fn record_aliases(&mut self) {
        let edges = self.edges.clone();
        self.note_aliases(&edges);
    }

    pub(super) fn note_aliases(&mut self, edges: &[crate::schema::Edge]) {
        for edge in edges {
            let Some(import) = &edge.python_import else {
                continue;
            };
            for (imported, local) in &import.bindings {
                if imported != "*" && local != imported {
                    self.aliases.insert(local.clone(), imported.clone());
                }
            }
        }
    }

    pub(super) fn imported_name<'a>(&'a self, name: &'a str) -> &'a str {
        self.aliases.get(name).map(String::as_str).unwrap_or(name)
    }

    pub(super) fn stamp_raw(&self, written: &str, raw: &mut crate::schema::RawCall) {
        raw.python_local = Some(written.to_owned());
        if let Some((imported, file, body)) = self.import_bindings.get(written) {
            raw.callee = Arc::from(imported.as_str());
            if !body {
                raw.python_import_file = Some(file.clone());
            }
        }
    }

    pub(super) fn named(&mut self, name: &str, line: usize) -> String {
        let resolved = self.aliases.get(name).cloned();
        let name = resolved.as_deref().unwrap_or(name);
        let local = make_id(&[&self.stem, name]);
        let local = ids::salted(&local, name, &self.collisions);
        if self.seen.contains(&local) {
            return local;
        }
        let id = make_id(&[name]);
        self.insert_node(schema::Node {
            id: Arc::from(id.clone()),
            label: Arc::from(name.to_owned()),
            source_location: Some(String::new()),
            origin_file: Some(self.path.to_owned()),
            ..schema::Node::default()
        });
        let _ = line;
        id
    }

    pub(super) fn call_edge(
        &self,
        source: &str,
        target: &str,
        line: usize,
        confidence: Confidence,
    ) -> Edge {
        Edge {
            source: Arc::from(source.to_owned()),
            target: Arc::from(target.to_owned()),
            relation: Arc::from("calls".to_owned()),
            context: Some("call".to_owned()),
            confidence,
            confidence_score: Some(if confidence == Confidence::Inferred {
                0.85
            } else {
                1.0
            }),
            source_file: Arc::from(self.path.to_owned()),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..Edge::default()
        }
    }

    /// File-wide bare-name map. Module-level definitions win; otherwise the first
    /// nested definition with that label, matching `label_to_nid` in the extractor.
    pub(super) fn file_label(&self, name: &str) -> Option<String> {
        if let Some(id) = self.free.get(name) {
            return Some(id.clone());
        }
        if let Some(id) = self.classes.get(name) {
            return Some(id.clone());
        }
        self.nested_labels.get(name).cloned()
    }

    fn index_functions(&mut self) {
        for ((owner, _), method) in &self.methods {
            self.method_owners
                .entry(method.clone())
                .or_insert_with(|| owner.clone());
        }
        for edge in &self.edges {
            let Some(import) = &edge.python_import else {
                continue;
            };
            let Some(file) = import.target_file.clone() else {
                continue;
            };
            for (imported, local) in &import.bindings {
                self.import_bindings
                    .entry(local.clone())
                    .or_insert_with(|| (imported.clone(), file.clone(), edge.python_body_import));
            }
        }
        for (id, body) in &self.bodies {
            if let Some(function) = body.parent() {
                self.functions.entry(id.clone()).or_insert(function);
            }
        }
    }

    fn index_labels(&mut self) {
        for node in &self.nodes {
            if !self.scope_parents.contains_key(node.id.as_ref()) {
                continue;
            }
            let label = node
                .label
                .trim_end_matches("()")
                .trim_start_matches('.')
                .to_owned();
            self.nested_labels
                .entry(label)
                .or_insert_with(|| node.id.to_string());
        }
    }

    pub(super) fn method_owner(&self, method: &str) -> Option<&str> {
        self.method_owners.get(method).map(String::as_str)
    }

    pub(super) fn is_local(&self, caller: &str, name: &str) -> bool {
        if !self.local_cache.borrow().contains_key(caller) {
            let mut locals: HashSet<String> = self
                .function_node(caller)
                .map(|node| {
                    crate::python::scope::local_names(
                        node,
                        self.source,
                        crate::python::scope::ComprehensionTargets::Exclude,
                    )
                })
                .unwrap_or_default()
                .into_iter()
                .map(str::to_owned)
                .collect();
            locals.extend(crate::python::scope::enclosing_locals(
                caller,
                self.source,
                |id| self.function_node(id),
                &self.scope_parents,
                &self.lexical,
                &mut self.scope_cache.borrow_mut(),
            ));
            self.local_cache
                .borrow_mut()
                .insert(caller.to_owned(), locals);
        }
        self.local_cache
            .borrow()
            .get(caller)
            .is_some_and(|locals| locals.contains(name))
    }

    pub(super) fn function_node(&self, id: &str) -> Option<Node<'t>> {
        self.functions.get(id).copied().or_else(|| {
            self.bodies
                .iter()
                .find(|(caller, _)| caller == id)
                .and_then(|(_, body)| body.parent())
        })
    }
}
