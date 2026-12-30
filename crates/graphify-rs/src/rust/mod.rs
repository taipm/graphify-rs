// Ported from graphify/extractors/rust.py:418-1477

mod calls;
mod census;
mod items;
mod macros;
mod names;
mod receiver;
mod syntax;
mod types;
mod uses;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use tree_sitter::{Node, Parser};

use crate::grammars::Grammar;
use crate::ids::{DeclIdRegistry, DeclKind, file_stem, make_id, short_salt};
use crate::rust::census::Census;
use crate::rust::syntax::{children, field_text};
use crate::schema::{self, Edge, FileExtraction, RustModule};
use std::sync::Arc;

pub fn extract(path: &str, source: &str) -> Result<FileExtraction, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&Grammar::Rust.into())
        .map_err(|error| error.to_string())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "the parser returned no syntax tree".to_owned())?;
    let root = tree.root_node();

    let mut extractor = Extractor::new(path, source, root);
    extractor.walk(root);
    let calls = calls::extract(&extractor);
    let Extractor {
        mut nodes,
        mut edges,
        use_roots,
        ..
    } = extractor;
    edges.extend(calls.edges);
    for node in nodes.iter_mut().filter(|node| node.source_file.is_empty()) {
        if let Some(roots) = use_roots.get(node.label.as_ref()) {
            node.rust_use_roots.clone_from(roots);
        }
    }
    Ok(FileExtraction {
        nodes,
        edges,
        raw_calls: calls.raw_calls,
        rust_modules: external_modules(root, path, source),
        ..FileExtraction::default()
    })
}

fn external_modules(root: Node, path: &str, source: &str) -> Vec<RustModule> {
    children(root)
        .into_iter()
        .filter(|item| item.kind() == "mod_item" && item.child_by_field_name("body").is_none())
        .filter_map(|item| field_text(item, "name", source))
        .map(|name| RustModule {
            file: path.to_owned(),
            name: name.to_owned(),
        })
        .collect()
}

#[derive(Debug)]
struct Implementor<'t> {
    self_type: Option<&'t str>,
    impl_key: Option<String>,
    written_id: String,
}

#[derive(Debug)]
struct Owner<'t> {
    id: String,
    implementor: Option<Implementor<'t>>,
}

impl<'t> Owner<'t> {
    fn self_type(&self) -> Option<&'t str> {
        self.implementor.as_ref()?.self_type
    }
}

struct Body<'t> {
    caller: String,
    block: Node<'t>,
    owner: Option<Rc<Owner<'t>>>,
}

type MethodKey<'t> = (String, &'t str);

struct Extractor<'t> {
    path: &'t str,
    source: &'t str,
    stem: String,
    file_id: String,
    census: Census<'t>,
    registry: DeclIdRegistry,
    seen: HashSet<String>,
    nodes: Vec<schema::Node>,
    node_index: HashMap<String, usize>,
    edges: Vec<Edge>,
    use_roots: HashMap<String, BTreeSet<String>>,
    macros: HashMap<&'t str, String>,
    impl_keys: HashMap<String, Option<String>>,
    methods: HashMap<MethodKey<'t>, BTreeSet<String>>,
    method_returns: HashMap<MethodKey<'t>, BTreeSet<String>>,
    function_returns: HashMap<&'t str, BTreeSet<String>>,
    bodies: Vec<Body<'t>>,
}

impl<'t> Extractor<'t> {
    fn new(path: &'t str, source: &'t str, root: Node<'t>) -> Self {
        let stem = file_stem(path);
        let file_id = make_id(&[&stem]);
        let mut extractor = Self {
            path,
            source,
            census: Census::new(root, source, &stem),
            registry: DeclIdRegistry::new(&[&file_id, &make_id(&[path])]),
            stem,
            file_id: file_id.clone(),
            seen: HashSet::new(),
            nodes: Vec::new(),
            node_index: HashMap::new(),
            edges: Vec::new(),
            use_roots: HashMap::new(),
            macros: HashMap::new(),
            impl_keys: HashMap::new(),
            methods: HashMap::new(),
            method_returns: HashMap::new(),
            function_returns: HashMap::new(),
            bodies: Vec::new(),
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        extractor.add_node(&file_id, name, 1);
        extractor
    }

    fn add_node(&mut self, id: &str, label: &str, line: usize) {
        self.insert_node(schema::Node {
            id: Arc::from(id.to_owned()),
            label: Arc::from(label.to_owned()),
            source_file: Arc::from(self.path.to_owned()),
            source_location: Some(format!("L{line}")),
            ..schema::Node::default()
        });
    }

    fn insert_node(&mut self, node: schema::Node) {
        if self.seen.insert(node.id.to_string()) {
            self.node_index
                .insert(node.id.to_string(), self.nodes.len());
            self.nodes.push(node);
        }
    }

    fn node_mut(&mut self, id: &str) -> Option<&mut schema::Node> {
        let index = *self.node_index.get(id)?;
        self.nodes.get_mut(index)
    }

    fn edge(&self, source: &str, target: &str, relation: &str, line: usize) -> Edge {
        Edge {
            source: Arc::from(source.to_owned()),
            target: Arc::from(target.to_owned()),
            relation: Arc::from(relation.to_owned()),
            source_file: Arc::from(self.path.to_owned()),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..Edge::default()
        }
    }

    fn add_edge(&mut self, source: &str, target: &str, relation: &str, line: usize) {
        self.edges.push(self.edge(source, target, relation, line));
    }

    fn item_id(&mut self, written_id: &str, name: &str) -> String {
        let id = if self.census.item_needs_salt(written_id, name) {
            make_id(&[written_id, &short_salt(name)])
        } else {
            written_id.to_owned()
        };
        self.registry.resolve(&id, name, DeclKind::Type, &self.seen)
    }

    fn file_item_id(&mut self, name: &str) -> String {
        let written_id = make_id(&[&self.stem, name]);
        self.item_id(&written_id, name)
    }

    fn member_id(&self, owner: &Owner, name: &str) -> String {
        let id = make_id(&[&owner.id, name]);
        let collides = owner.implementor.as_ref().is_some_and(|implementor| {
            self.census.member_needs_salt(&implementor.written_id, name)
        });
        if collides {
            make_id(&[&id, &short_salt(name)])
        } else {
            id
        }
    }

    fn named_type(&mut self, name: &str) -> String {
        let local = self.file_item_id(name);
        if self.seen.contains(&local) || self.census.referable_types.contains(name) {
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
        id
    }

    fn comes_from_this_crate(&self, name: &str) -> bool {
        self.use_roots.get(name).is_none_or(|roots| {
            roots
                .iter()
                .all(|root| matches!(root.as_str(), "crate" | "super" | "self"))
        })
    }
}
