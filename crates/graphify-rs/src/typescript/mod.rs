// Ported from graphify/extract.py:1633-1679, graphify/extract.py:2592-2632
// and graphify/extractors/engine.py:11558-11640

mod assign;
mod bindings;
mod call_help;
mod calls;
mod cjs;
mod config;
mod dynamic;
mod imports;
mod items;
mod nested;
pub(crate) mod paths;
mod props;
mod rationale;
mod receivers;
mod require;
mod shadow;
mod types;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tree_sitter::{Node, Parser};

use crate::grammars::Grammar;
use crate::ids::{DeclIdRegistry, file_stem, make_id};
use crate::schema::{self, Edge, FileExtraction, RawCall};

pub use config::extract_config;
pub use paths::is_js_ts;

thread_local! {
    static TS_PARSER: std::cell::RefCell<Parser> = std::cell::RefCell::new({
        let mut parser = Parser::new();
        let _ = parser.set_language(&Grammar::TypeScript.into());
        parser
    });
    static TSX_PARSER: std::cell::RefCell<Parser> = std::cell::RefCell::new({
        let mut parser = Parser::new();
        let _ = parser.set_language(&Grammar::Tsx.into());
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
    let grammar = grammar(path);
    let tree = if matches!(grammar, Grammar::Tsx) {
        TSX_PARSER.with(|parser| {
            parser
                .borrow_mut()
                .parse(source, None)
                .ok_or_else(|| "the parser returned no syntax tree".to_owned())
        })?
    } else {
        TS_PARSER.with(|parser| {
            parser
                .borrow_mut()
                .parse(source, None)
                .ok_or_else(|| "the parser returned no syntax tree".to_owned())
        })?
    };
    bindings::clear_binding_memo();
    let mut extractor = Extractor::new(root, path, source);
    extractor.walk(tree.root_node(), None);
    calls::track_module_closures(tree.root_node(), &mut extractor);
    let (call_edges, mut raw_calls) = calls::extract(&extractor);
    receivers::annotate(tree.root_node(), source, &mut raw_calls);
    let file_id = extractor.file_id.clone();
    let Extractor {
        mut nodes,
        mut edges,
        ..
    } = extractor;
    edges.extend(call_edges);
    types::extract(tree.root_node(), source, path, &nodes, &mut edges);
    rationale::extract(path, source, &file_id, &mut nodes, &mut edges);
    dynamic::extract(
        root,
        path,
        source,
        tree.root_node(),
        &file_id,
        &mut nodes,
        &mut edges,
    );
    module_indirect(
        tree.root_node(),
        source,
        path,
        &file_id,
        &nodes,
        &mut edges,
        &mut raw_calls,
    );
    Ok(FileExtraction {
        nodes,
        edges,
        raw_calls,
        ..FileExtraction::default()
    })
}

fn module_indirect(
    root: Node,
    source: &str,
    path: &str,
    file_id: &str,
    nodes: &[schema::Node],
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    let locals: std::collections::HashMap<&str, &str> = nodes
        .iter()
        .filter(|node| {
            node.source_file == path.into()
                && node.callable
                && !node.callable_class
                && !node.label.starts_with('.')
        })
        .map(|node| (node.label.trim_end_matches("()"), node.id.as_ref()))
        .collect();
    crate::syntax::walk_below(root, |node| {
        if matches!(
            node.kind(),
            "function_declaration"
                | "generator_function_declaration"
                | "method_definition"
                | "arrow_function"
                | "function_expression"
                | "function"
                | "generator_function"
        ) {
            return false;
        }
        if node.kind() == "call_expression"
            && let Some(args) = node.child_by_field_name("arguments")
        {
            for arg in crate::syntax::named_children(args) {
                if arg.kind() != "identifier" {
                    continue;
                }
                let name = crate::syntax::text(arg, source);
                if let Some(target) = locals.get(name) {
                    edges.push(Edge {
                        source: file_id.to_owned().into(),
                        target: (*target).to_owned().into(),
                        relation: "indirect_call".to_owned().into(),
                        context: Some("argument".to_owned()),
                        confidence: crate::schema::Confidence::Inferred,
                        confidence_score: Some(0.85),
                        source_file: path.to_owned().into(),
                        source_location: Some(format!("L{}", crate::syntax::line(arg))),
                        weight: Some(1.0),
                        ..Edge::default()
                    });
                } else {
                    raw_calls.push(RawCall {
                        caller_nid: file_id.to_owned().into(),
                        callee: name.to_owned().into(),
                        indirect: true,
                        context: Some("argument".to_owned()),
                        source_file: path.to_owned().into(),
                        source_location: Some(format!("L{}", crate::syntax::line(arg))),
                        ..RawCall::default()
                    });
                }
            }
        }
        if node.kind() == "object" || node.kind() == "array" {
            for child in crate::syntax::named_children(node) {
                let ident =
                    if matches!(child.kind(), "shorthand_property_identifier" | "identifier") {
                        Some(child)
                    } else {
                        child.child_by_field_name("value")
                    };
                if let Some(ident) = ident
                    && matches!(ident.kind(), "identifier" | "shorthand_property_identifier")
                {
                    let name = crate::syntax::text(ident, source);
                    if let Some(target) = locals.get(name) {
                        edges.push(Edge {
                            source: file_id.to_owned().into(),
                            target: (*target).to_owned().into(),
                            relation: "indirect_call".to_owned().into(),
                            context: Some("collection".to_owned()),
                            confidence: crate::schema::Confidence::Inferred,
                            confidence_score: Some(0.85),
                            source_file: path.to_owned().into(),
                            source_location: Some(format!("L{}", crate::syntax::line(ident))),
                            weight: Some(1.0),
                            ..Edge::default()
                        });
                    } else {
                        raw_calls.push(RawCall {
                            caller_nid: file_id.to_owned().into(),
                            callee: name.to_owned().into(),
                            indirect: true,
                            context: Some("collection".to_owned()),
                            source_file: path.to_owned().into(),
                            source_location: Some(format!("L{}", crate::syntax::line(ident))),
                            ..RawCall::default()
                        });
                    }
                }
            }
        }
        true
    });
}

fn grammar(path: &str) -> Grammar {
    if path.ends_with(".tsx")
        || path.ends_with(".jsx")
        || path.ends_with(".js")
        || path.ends_with(".mjs")
        || path.ends_with(".cjs")
    {
        Grammar::Tsx
    } else {
        Grammar::TypeScript
    }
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
    pub(super) free: HashMap<String, String>,
    pub(super) import_aliases: HashMap<String, String>,
    pub(super) methods: HashMap<(String, String), String>,
    pub(super) bodies: Vec<(String, Node<'t>)>,
    pub(super) pending: Vec<RawCall>,
    pub(super) namespace: Vec<String>,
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
            free: HashMap::new(),
            import_aliases: HashMap::new(),
            methods: HashMap::new(),
            bodies: Vec::new(),
            pending: Vec::new(),
            namespace: Vec::new(),
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        extractor.add_node(&file_id, name, 1, false, false);
        extractor
    }

    pub(super) fn add_node(
        &mut self,
        id: &str,
        label: &str,
        line: usize,
        callable: bool,
        callable_class: bool,
    ) {
        let metadata = if self.namespace.is_empty() {
            None
        } else {
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                "namespace".to_owned(),
                serde_json::Value::String(self.namespace.join(".")),
            );
            Some(metadata)
        };
        self.insert_node(schema::Node {
            id: id.to_owned().into(),
            label: label.to_owned().into(),
            callable,
            callable_class,
            metadata,
            source_file: self.path.to_owned().into(),
            source_location: Some(format!("L{line}")),
            ..schema::Node::default()
        });
    }

    pub(super) fn insert_node(&mut self, node: schema::Node) {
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
            source: source.to_owned().into(),
            target: target.to_owned().into(),
            relation: relation.to_owned().into(),
            context: context.map(str::to_owned),
            source_file: self.path.to_owned().into(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..Edge::default()
        });
    }

    pub(super) fn top_id(&self, name: &str) -> String {
        if self.namespace.is_empty() {
            make_id(&[&self.stem, name])
        } else {
            make_id(&[&self.stem, &self.namespace.join("."), name])
        }
    }

    pub(super) fn declare(
        &mut self,
        written: &str,
        name: &str,
        kind: crate::ids::DeclKind,
    ) -> String {
        self.registry.resolve(written, name, kind, &self.seen)
    }
}
