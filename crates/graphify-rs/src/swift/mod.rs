// Ported from graphify/extract.py:1983-2006, graphify/extract.py:5239-5253
// and graphify/extractors/engine.py:11558-12600

mod calls;
mod items;
mod types;

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Parser};

use crate::grammars::Grammar;
use crate::ids::{DeclIdRegistry, file_stem, make_id};
use crate::schema::{self, Edge, FileExtraction};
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
    calls::extract(&mut extractor);
    Ok(FileExtraction {
        nodes: extractor.nodes,
        edges: extractor.edges,
        raw_calls: extractor.raw_calls,
        swift_types: extractor.swift_types,
        swift_factories: extractor.swift_factories,
        ..FileExtraction::default()
    })
}

pub(super) struct Owner {
    pub id: String,
    pub name: String,
}

pub(super) struct Body<'t> {
    pub caller: String,
    pub node: Node<'t>,
}

pub(super) struct Extractor<'t> {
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
    ambiguous: HashSet<String>,
    pub paths: HashMap<String, String>,
    pub extensions: HashMap<String, (String, usize)>,
    pub bodies: Vec<Body<'t>>,
    pub protocols: HashSet<String>,
    pub classes: HashSet<String>,
    pub initializers: Vec<(String, Node<'t>)>,
    pub raw_calls: Vec<schema::RawCall>,
    pub swift_types: HashMap<String, String>,
    pub swift_factories: HashMap<String, (String, String)>,
}

impl<'t> Extractor<'t> {
    fn new(path: &'t str, source: &'t str, root: Node<'t>) -> Self {
        let stem = file_stem(path);
        let file_id = make_id(&[&stem]);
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
            locals: HashMap::new(),
            ambiguous: HashSet::new(),
            paths: HashMap::new(),
            extensions: HashMap::new(),
            bodies: Vec::new(),
            protocols: HashSet::new(),
            classes: HashSet::new(),
            initializers: Vec::new(),
            raw_calls: Vec::new(),
            swift_types: HashMap::new(),
            swift_factories: HashMap::new(),
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        extractor.add_node(&file_id, name, 1, false, false);
        scan_types(
            root,
            source,
            &mut extractor.protocols,
            &mut extractor.classes,
        );
        extractor
    }

    fn walk(&mut self, node: Node<'t>, owner: Option<&Owner>) {
        match node.kind() {
            "class_declaration" | "protocol_declaration" => {
                if let Some(declared) = items::declare_type(self, node, owner) {
                    if let Some(body) = type_body(node) {
                        for child in children(body) {
                            self.walk(child, Some(&declared));
                        }
                    }
                    return;
                }
            }
            "function_declaration"
            | "protocol_function_declaration"
            | "init_declaration"
            | "deinit_declaration"
            | "subscript_declaration"
            | "macro_declaration" => {
                items::declare_function(self, node, owner);
                return;
            }
            "enum_entry" => {
                items::declare_case(self, node, owner);
                return;
            }
            "property_declaration" if owner.is_some() => {
                items::declare_property(self, node, owner);
                return;
            }
            "import_declaration" => {
                items::declare_import(self, node);
                return;
            }
            _ => {}
        }
        for child in children(node) {
            self.walk(child, owner);
        }
    }

    pub fn add_node(&mut self, id: &str, label: &str, line: usize, callable: bool, class: bool) {
        self.insert(schema::Node {
            id: id.into(),
            label: label.into(),
            callable,
            callable_class: class,
            source_file: self.path.into(),
            source_location: Some(format!("L{line}")),
            ..schema::Node::default()
        });
    }

    pub fn insert(&mut self, node: schema::Node) {
        if self.seen.insert(node.id.to_string()) {
            self.node_index
                .insert(node.id.to_string(), self.nodes.len());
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
            source: source.into(),
            target: target.into(),
            relation: relation.into(),
            context: context.map(str::to_owned),
            source_file: self.path.into(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..Edge::default()
        });
    }

    pub fn declare(&mut self, name: &str, kind: crate::ids::DeclKind) -> String {
        let written = make_id(&[&self.stem, name]);
        self.registry.resolve(&written, name, kind, &self.seen)
    }

    pub fn member(&mut self, owner: &str, name: &str, kind: crate::ids::DeclKind) -> String {
        let written = make_id(&[owner, name]);
        self.registry.resolve(&written, name, kind, &self.seen)
    }

    pub fn shared_stub(&mut self, name: &str) -> String {
        let id = make_id(&[name]);
        self.insert(schema::Node {
            id: id.as_str().into(),
            label: name.into(),
            source_location: Some(String::new()),
            ..schema::Node::default()
        });
        id
    }

    pub fn bind_local(&mut self, name: &str, id: &str) {
        if self.ambiguous.contains(name) {
            return;
        }
        if let Some(existing) = self.locals.get(name)
            && existing != id
        {
            self.locals.remove(name);
            self.ambiguous.insert(name.to_owned());
            return;
        }
        self.locals.insert(name.to_owned(), id.to_owned());
    }

    pub fn named(&mut self, name: &str) -> String {
        if let Some(local) = self.locals.get(name) {
            return local.clone();
        }
        let id = make_id(&[name]);
        if self.node_mut(&id).is_some() {
            return id;
        }
        self.insert(schema::Node {
            id: id.as_str().into(),
            label: name.into(),
            source_location: Some(String::new()),
            origin_file: Some(self.path.to_owned()),
            ..schema::Node::default()
        });
        id
    }

    pub fn type_path(node: Node<'t>, source: &'t str) -> Vec<&'t str> {
        let mut parts = Vec::new();
        collect_type_path(node, source, &mut parts);
        parts
    }

    pub fn type_name(node: Node<'t>, source: &'t str) -> Option<&'t str> {
        if node.kind() == "type_identifier" {
            return Some(text(node, source));
        }
        children(node).into_iter().find_map(|child| {
            if matches!(
                child.kind(),
                "user_type"
                    | "type_annotation"
                    | "optional_type"
                    | "array_type"
                    | "dictionary_type"
                    | "function_type"
                    | "tuple_type"
            ) || child.kind() == "type_identifier"
            {
                Self::type_name(child, source)
            } else {
                None
            }
        })
    }
}

fn scan_types(
    node: Node<'_>,
    source: &str,
    protocols: &mut HashSet<String>,
    classes: &mut HashSet<String>,
) {
    if node.kind() == "protocol_declaration"
        && let Some(name) = Extractor::type_name(node, source)
    {
        protocols.insert(name.to_owned());
    }
    if node.kind() == "class_declaration"
        && !children(node)
            .into_iter()
            .any(|child| child.kind() == "extension")
        && let Some(name) = Extractor::type_name(node, source)
    {
        classes.insert(name.to_owned());
    }
    for child in children(node) {
        scan_types(child, source, protocols, classes);
    }
}

fn collect_type_path<'t>(node: Node<'t>, source: &'t str, parts: &mut Vec<&'t str>) {
    if node.kind() == "type_identifier" {
        parts.push(text(node, source));
        return;
    }
    for child in children(node) {
        if matches!(child.kind(), "user_type" | "type_identifier") {
            collect_type_path(child, source, parts);
        }
    }
}

fn type_body(node: Node<'_>) -> Option<Node<'_>> {
    children(node).into_iter().find(|child| {
        matches!(
            child.kind(),
            "class_body" | "protocol_body" | "enum_class_body"
        )
    })
}

pub(super) fn node_line(node: Node<'_>) -> usize {
    line(node)
}
