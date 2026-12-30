// Ported from graphify/extract.py:1633-1679 and graphify/extract.py:2592-2610

mod calls;
mod config;
mod imports;
mod items;
mod locals;
pub(crate) mod paths;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tree_sitter::{Node as TsNode, Parser};

use crate::grammars::Grammar;
use crate::ids::{DeclIdRegistry, file_stem, make_id};
use crate::schema::{self, Edge, FileExtraction};

pub fn extract(root: &Path, path: &str, source: &str) -> Result<FileExtraction, String> {
    let grammar = if path.ends_with(".tsx") {
        Grammar::Tsx
    } else {
        Grammar::TypeScript
    };
    let mut parser = Parser::new();
    parser
        .set_language(&grammar.into())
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
    let tree_root = tree.root_node();
    let mut extractor = Extractor::new(root, path, source);
    extractor.walk(tree_root, None);
    extractor.stamp_facts(tree_root);
    let raw_calls = calls::extract(&extractor);
    Ok(FileExtraction {
        nodes: extractor.nodes,
        edges: extractor.edges,
        raw_calls,
        ..FileExtraction::default()
    })
}

pub fn extract_config(path: &str, source: &str) -> Result<FileExtraction, String> {
    config::extract_config(path, source)
}

pub(super) struct Extractor<'t> {
    pub(super) root: &'t Path,
    pub(super) path: &'t str,
    pub(super) source: &'t str,
    pub(super) stem: String,
    pub(super) file_id: String,
    pub(super) registry: DeclIdRegistry,
    pub(super) seen: HashSet<String>,
    pub(super) nodes: Vec<schema::Node>,
    pub(super) node_index: HashMap<String, usize>,
    pub(super) edges: Vec<Edge>,
    pub(super) classes: HashMap<String, String>,
    pub(super) class_names: HashMap<String, String>,
    pub(super) free: HashMap<String, String>,
    pub(super) methods: HashMap<(String, String), String>,
    pub(super) method_owners: HashMap<String, String>,
    pub(super) bodies: Vec<(String, TsNode<'t>)>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) default_imports: Vec<(String, String)>,
    pub(super) default_export: Option<String>,
    pub(super) fields: HashMap<String, HashMap<String, String>>,
}

impl<'t> Extractor<'t> {
    fn new(root: &'t Path, path: &'t str, source: &'t str) -> Self {
        let stem = file_stem(path);
        let file_id = make_id(&[&stem]);
        let mut extractor = Self {
            root,
            path,
            source,
            registry: DeclIdRegistry::new(&[&file_id]),
            stem,
            file_id: file_id.clone(),
            seen: HashSet::new(),
            nodes: Vec::new(),
            node_index: HashMap::new(),
            edges: Vec::new(),
            classes: HashMap::new(),
            class_names: HashMap::new(),
            free: HashMap::new(),
            methods: HashMap::new(),
            method_owners: HashMap::new(),
            bodies: Vec::new(),
            aliases: HashMap::new(),
            default_imports: Vec::new(),
            default_export: None,
            fields: HashMap::new(),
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
    ) {
        self.edges.push(Edge {
            source: source.to_owned(),
            target: target.to_owned(),
            relation: relation.to_owned(),
            context: context.map(str::to_owned),
            source_file: self.path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            confidence_score: Some(1.0),
            ..Edge::default()
        });
    }

    pub(super) fn method_owner(&self, method: &str) -> Option<&str> {
        let owner = self.method_owners.get(method)?;
        self.class_names.get(owner).map(String::as_str)
    }

    pub(super) fn field_type(&self, method: &str, field: &str) -> Option<String> {
        let owner = self.method_owners.get(method)?;
        self.fields.get(owner)?.get(field).cloned()
    }

    fn stamp_facts(&mut self, tree_root: TsNode<'t>) {
        if self.default_export.is_none() {
            self.default_export = imports::default_export_name(tree_root, self.source);
        }
        self.resolve_default_aliases(tree_root);
        if let Some(name) = self.default_export.clone()
            && let Some(file) = self.node_mut(&self.file_id.clone())
        {
            let metadata = file.metadata.get_or_insert_with(serde_json::Map::new);
            metadata.insert(
                "ts_default_export".to_owned(),
                serde_json::Value::String(name),
            );
        }
        if !self.default_imports.is_empty() {
            let defaults = self.default_imports.clone();
            let file_id = self.file_id.clone();
            if let Some(file) = self.node_mut(&file_id) {
                let metadata = file.metadata.get_or_insert_with(serde_json::Map::new);
                let mut map = serde_json::Map::new();
                for (local, target) in defaults {
                    map.insert(local, serde_json::Value::String(target));
                }
                metadata.insert(
                    "ts_default_imports".to_owned(),
                    serde_json::Value::Object(map),
                );
            }
        }
        let fields = self.fields.clone();
        for (owner, table) in fields {
            if table.is_empty() {
                continue;
            }
            if let Some(node) = self.node_mut(&owner) {
                let metadata = node.metadata.get_or_insert_with(serde_json::Map::new);
                let mut map = serde_json::Map::new();
                for (name, ty) in table {
                    map.insert(name, serde_json::Value::String(ty));
                }
                metadata.insert("_ts_fields".to_owned(), serde_json::Value::Object(map));
            }
        }
    }

    fn resolve_default_aliases(&mut self, _tree_root: TsNode<'t>) {
        let defaults = self.default_imports.clone();
        for (local, target) in defaults {
            let Ok(source) = std::fs::read_to_string(self.root.join(&target)) else {
                continue;
            };
            let grammar = if target.ends_with(".tsx") {
                Grammar::Tsx
            } else {
                Grammar::TypeScript
            };
            let mut parser = Parser::new();
            if parser.set_language(&grammar.into()).is_err() {
                continue;
            }
            let Some(tree) = parser.parse(&source, None) else {
                continue;
            };
            if let Some(exported) = imports::default_export_name(tree.root_node(), &source) {
                self.aliases.insert(local, exported);
            }
        }
    }
}
