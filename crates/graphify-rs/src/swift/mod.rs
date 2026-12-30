// Ported from graphify/extract.py:1983-2006, graphify/extract.py:5239-5253
// and graphify/extractors/engine.py:11558-12063

mod calls;
mod items;
mod names;
mod receivers;

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Parser};

use crate::grammars::Grammar;
use crate::ids::{DeclIdRegistry, DeclKind, file_stem, make_id};
use crate::schema::{self, Edge, FileExtraction};
use crate::swift::names::pre_scan;
use crate::syntax::{children, line, text};

pub fn extract(path: &str, source: &str) -> Result<FileExtraction, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&Grammar::Swift.into())
        .map_err(|error| error.to_string())?;
    let padded;
    let source = if source.is_empty() || source.ends_with('\n') {
        source
    } else {
        padded = format!("{source}\n");
        padded.as_str()
    };
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "the parser returned no syntax tree".to_owned())?;
    let mut extractor = Extractor::new(path, source, tree.root_node());
    extractor.walk(tree.root_node(), None);
    extractor.finish_tables();
    let (call_edges, raw_calls) = calls::extract(&extractor);
    extractor.edges.extend(call_edges);
    Ok(FileExtraction {
        nodes: extractor.nodes,
        edges: extractor.edges,
        raw_calls,
        ..FileExtraction::default()
    })
}

pub(super) struct Extractor<'t> {
    pub(super) path: &'t str,
    pub(super) source: &'t str,
    pub(super) stem: String,
    pub(super) file_id: String,
    pub(super) registry: DeclIdRegistry,
    pub(super) seen: HashSet<String>,
    pub(super) nodes: Vec<schema::Node>,
    pub(super) node_index: HashMap<String, usize>,
    pub(super) edges: Vec<Edge>,
    pub(super) protocols: HashSet<String>,
    pub(super) classes: HashSet<String>,
    pub(super) type_paths: HashMap<String, String>,
    pub(super) type_table: HashMap<String, String>,
    pub(super) factory: HashMap<String, (String, String)>,
    pub(super) bodies: Vec<(String, Node<'t>)>,
    pub(super) initializers: Vec<(String, Node<'t>)>,
    pub(super) methods: HashMap<(String, String), String>,
    pub(super) method_owner: HashMap<String, String>,
    pub(super) bases: HashMap<String, Vec<String>>,
    pub(super) member_groups: HashMap<(String, String), HashMap<String, HashSet<String>>>,
    pub(super) file_member_names: Option<HashMap<String, HashSet<String>>>,
}

impl<'t> Extractor<'t> {
    fn new(path: &'t str, source: &'t str, root: Node<'t>) -> Self {
        let stem = file_stem(path);
        let file_id = make_id(&[&stem]);
        let (protocols, classes) = pre_scan(root, source);
        let mut extractor = Self {
            path,
            source,
            registry: DeclIdRegistry::new(&[&file_id]),
            stem,
            file_id: file_id.clone(),
            seen: HashSet::new(),
            nodes: Vec::new(),
            node_index: HashMap::new(),
            edges: Vec::new(),
            protocols,
            classes,
            type_paths: HashMap::new(),
            type_table: HashMap::new(),
            factory: HashMap::new(),
            bodies: Vec::new(),
            initializers: Vec::new(),
            methods: HashMap::new(),
            method_owner: HashMap::new(),
            bases: HashMap::new(),
            member_groups: HashMap::new(),
            file_member_names: None,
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

    fn walk(&mut self, node: Node<'t>, parent_class: Option<&str>) {
        match node.kind() {
            "import_declaration" => self.import(node),
            "class_declaration" | "protocol_declaration" => self.class(node, parent_class),
            "function_declaration"
            | "protocol_function_declaration"
            | "init_declaration"
            | "deinit_declaration"
            | "subscript_declaration"
            | "macro_declaration" => self.function(node, parent_class),
            "property_declaration" if parent_class.is_some() => {
                self.property(node, parent_class.unwrap_or_default());
            }
            "enum_entry" if parent_class.is_some() => {
                self.enum_entry(node, parent_class.unwrap_or_default());
            }
            "ERROR" => {
                for child in children(node) {
                    self.walk(child, parent_class);
                }
            }
            _ => {
                for child in children(node) {
                    self.walk(child, None);
                }
            }
        }
    }

    fn finish_tables(&mut self) {
        let bodies = self.bodies.clone();
        for (_, body) in bodies {
            receivers::local_var_types(body, self.source, &mut self.type_table, &mut self.factory);
        }
        if self.type_table.is_empty() && self.factory.is_empty() {
            return;
        }
        let mut metadata = serde_json::Map::new();
        if !self.type_table.is_empty() {
            metadata.insert(
                "swift_type_table".to_owned(),
                serde_json::to_value(&self.type_table).unwrap_or(serde_json::Value::Null),
            );
        }
        if !self.factory.is_empty() {
            let factory: HashMap<String, Vec<String>> = self
                .factory
                .iter()
                .map(|(name, (ty, method))| (name.clone(), vec![ty.clone(), method.clone()]))
                .collect();
            metadata.insert(
                "swift_factory".to_owned(),
                serde_json::to_value(factory).unwrap_or(serde_json::Value::Null),
            );
        }
        if let Some(node) = self.node_mut(&self.file_id.clone()) {
            let mut merged = node.metadata.take().unwrap_or_default();
            merged.extend(metadata);
            node.metadata = Some(merged);
        }
    }

    pub(super) fn add_node(&mut self, id: &str, label: &str, line: usize) {
        self.insert_node(schema::Node {
            id: id.to_owned(),
            label: label.to_owned(),
            source_file: self.path.to_owned(),
            source_location: Some(format!("L{line}")),
            ..schema::Node::default()
        });
    }

    pub(super) fn insert_node(&mut self, node: schema::Node) {
        if self.seen.insert(node.id.clone()) {
            self.node_index.insert(node.id.clone(), self.nodes.len());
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
        metadata: Option<serde_json::Map<String, serde_json::Value>>,
    ) {
        self.edges.push(Edge {
            source: source.to_owned(),
            target: target.to_owned(),
            relation: relation.to_owned(),
            context: context.map(str::to_owned),
            source_file: self.path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            metadata,
            ..Edge::default()
        });
    }

    pub(super) fn declare(
        &mut self,
        nid: &str,
        name: &str,
        kind: DeclKind,
        label: &str,
        line: usize,
    ) -> String {
        let resolved = self.registry.resolve(nid, name, kind, &self.seen);
        self.add_node(&resolved, label, line);
        resolved
    }

    pub(super) fn named(&mut self, name: &str) -> String {
        if let Some(declared) = self.registry.lookup(name, &DeclKind::ALL) {
            return declared.to_owned();
        }
        let local = make_id(&[&self.stem, name]);
        if self.seen.contains(&local) && local != self.file_id {
            return local;
        }
        let id = make_id(&[name]);
        if !self.seen.contains(&id) {
            self.insert_node(schema::Node {
                id: id.clone(),
                label: name.to_owned(),
                source_location: Some(String::new()),
                origin_file: Some(self.path.to_owned()),
                ..schema::Node::default()
            });
        }
        id
    }

    pub(super) fn stub_or_local(&mut self, name: &str) -> String {
        let local = make_id(&[&self.stem, name]);
        if self.seen.contains(&local) {
            return local;
        }
        let id = make_id(&[name]);
        if !self.seen.contains(&id) {
            self.insert_node(schema::Node {
                id: id.clone(),
                label: name.to_owned(),
                source_location: Some(String::new()),
                origin_file: Some(self.path.to_owned()),
                ..schema::Node::default()
            });
        }
        id
    }

    pub(super) fn source_backed(&self, id: &str) -> bool {
        self.node_index
            .get(id)
            .and_then(|index| self.nodes.get(*index))
            .is_some_and(|node| !node.source_file.is_empty())
    }

    pub(super) fn label_index(&self) -> HashMap<String, String> {
        let mut labels = HashMap::new();
        for node in &self.nodes {
            if node.node_type.as_deref() == Some("namespace") {
                continue;
            }
            let normalised = node
                .label
                .trim_matches(['(', ')'])
                .trim_start_matches('.')
                .to_owned();
            labels.insert(normalised, node.id.clone());
        }
        labels
    }
}

fn import_module(node: Node, source: &str) -> Option<(String, String)> {
    children(node).into_iter().find_map(|child| {
        if child.kind() != "identifier" {
            return None;
        }
        let raw = text(child, source);
        (!raw.is_empty()).then(|| (make_id(&[raw]), raw.to_owned()))
    })
}

impl Extractor<'_> {
    fn import(&mut self, node: Node) {
        let Some((id, label)) = import_module(node, self.source) else {
            return;
        };
        let line = line(node);
        self.add_edge(
            &self.file_id.clone(),
            &id,
            "imports",
            line,
            Some("import"),
            None,
        );
        if !self.seen.contains(&id) {
            self.insert_node(schema::Node {
                id,
                label,
                source_file: self.path.to_owned(),
                source_location: Some(format!("L{line}")),
                node_type: Some("module".to_owned()),
                ..schema::Node::default()
            });
        }
    }
}
