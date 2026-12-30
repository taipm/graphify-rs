// Ported from graphify/extract.py:1633-1679, graphify/extract.py:2592-2610
// and graphify/extractors/engine.py:11558-12600

mod config;
mod imports;
mod items;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tree_sitter::{Node, Parser};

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
    let mut extractor = Extractor::new(root, path, source);
    extractor.walk(tree.root_node(), None);
    items::calls(&mut extractor, tree.root_node());
    Ok(FileExtraction {
        nodes: extractor.nodes,
        edges: extractor.edges,
        raw_calls: extractor.raw_calls,
        ..FileExtraction::default()
    })
}

pub fn extract_config(path: &str, source: &str) -> Result<FileExtraction, String> {
    config::extract(path, source)
}

pub(super) struct Owner {
    pub id: String,
}

pub(super) struct Extractor<'t> {
    pub root: &'t Path,
    pub path: &'t str,
    pub source: &'t str,
    pub stem: String,
    pub file_id: String,
    registry: DeclIdRegistry,
    seen: HashSet<String>,
    pub nodes: Vec<schema::Node>,
    node_index: HashMap<String, usize>,
    pub edges: Vec<Edge>,
    pub locals: HashMap<String, String>,
    pub imported: HashMap<String, String>,
    pub raw_calls: Vec<schema::RawCall>,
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
            locals: HashMap::new(),
            imported: HashMap::new(),
            raw_calls: Vec::new(),
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        extractor.add_node(&file_id, name, 1, false, false);
        extractor
    }

    fn walk(&mut self, node: Node<'t>, owner: Option<&Owner>) {
        match node.kind() {
            "class_declaration"
            | "abstract_class_declaration"
            | "interface_declaration"
            | "enum_declaration"
            | "type_alias_declaration" => {
                if let Some(declared) = items::declare_type(self, node) {
                    if let Some(body) = node.child_by_field_name("body") {
                        for child in crate::syntax::children(body) {
                            self.walk(child, Some(&declared));
                        }
                    } else {
                        self.walk_type_members(node, &declared);
                    }
                    return;
                }
            }
            "function_declaration"
            | "generator_function_declaration"
            | "method_definition"
            | "method_signature"
            | "abstract_method_signature" => {
                items::declare_function(self, node, owner);
                return;
            }
            "property_signature" if owner.is_some() => {
                items::declare_function_property(self, node, owner);
                return;
            }
            "lexical_declaration" | "variable_declaration" if owner.is_none() => {
                items::declare_bindings(self, node, owner);
                return;
            }
            "import_statement" | "export_statement" => {
                imports::declare(self, node);
            }
            _ => {}
        }
        for child in crate::syntax::children(node) {
            if matches!(
                node.kind(),
                "function_declaration" | "method_definition" | "generator_function_declaration"
            ) {
                continue;
            }
            self.walk(child, owner);
        }
    }

    fn walk_type_members(&mut self, node: Node<'t>, owner: &Owner) {
        for child in crate::syntax::children(node) {
            if child.kind() == "object_type" {
                for member in crate::syntax::children(child) {
                    self.walk(member, Some(owner));
                }
            } else {
                self.walk_type_members(child, owner);
            }
        }
    }

    pub fn add_node(&mut self, id: &str, label: &str, line: usize, callable: bool, class: bool) {
        self.insert(schema::Node {
            id: id.to_owned(),
            label: label.to_owned(),
            callable,
            callable_class: class,
            source_file: self.path.to_owned(),
            source_location: Some(format!("L{line}")),
            ..schema::Node::default()
        });
    }

    pub fn insert(&mut self, node: schema::Node) {
        if self.seen.insert(node.id.clone()) {
            self.node_index.insert(node.id.clone(), self.nodes.len());
            self.nodes.push(node);
        }
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut schema::Node> {
        let index = *self.node_index.get(id)?;
        self.nodes.get_mut(index)
    }

    pub fn add_edge(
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
            ..Edge::default()
        });
    }

    pub fn declare(&mut self, name: &str, kind: crate::ids::DeclKind) -> String {
        let written = make_id(&[&self.stem, name]);
        self.registry.resolve(&written, name, kind, &self.seen)
    }

    pub fn member(&self, owner: &str, name: &str) -> String {
        make_id(&[owner, name])
    }
}
