// Ported from graphify/extractors/blood_ts.py:253-549

mod calls;
mod items;
mod manifest;
mod names;
mod syntax;

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node as TsNode, Parser};

use crate::grammars::Grammar;
use crate::ids::{file_stem, make_id};
use crate::schema::{Confidence, Edge, FileExtraction, Node, RawCall};
use crate::syntax::named_children;
use std::sync::Arc;

pub fn extract(path: &str, source: &str) -> Result<FileExtraction, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&Grammar::Blood.into())
        .map_err(|error| error.to_string())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| "the parser returned no syntax tree".to_owned())?;
    let root = tree.root_node();
    let mut extract = Extract::new(path, source);
    extract.add_node(&extract.file_id.clone(), file_label(path), 1);
    if manifest::is_manifest(root) {
        manifest::extract_manifest(&mut extract, root);
        return Ok(extract.finish());
    }
    extract.module_nid = items::module_nid(&extract, root);
    let top = named_children(root);
    let container = extract.module_nid.clone();
    items::walk(&mut extract, &top, &container, false);
    calls::extract_calls(&mut extract);
    calls::extract_type_refs(&mut extract);
    Ok(extract.finish())
}

fn file_label(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(super) struct Extract<'a, 't> {
    pub path: &'a str,
    pub source: &'a str,
    pub stem: String,
    pub file_id: String,
    pub module_nid: String,
    pub seen: HashSet<String>,
    pub seen_edges: HashSet<(String, String, String)>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub raw_calls: Vec<RawCall>,
    pub free_fns: HashMap<String, Option<String>>,
    pub types: HashMap<String, Option<String>>,
    pub bodies: Vec<(String, TsNode<'t>)>,
    pub type_refs: Vec<(String, String, usize, &'static str)>,
}

impl<'a, 't> Extract<'a, 't> {
    fn new(path: &'a str, source: &'a str) -> Self {
        let stem = file_stem(path);
        // Upstream mints the file node from the path including `.blood`; extract()
        // later remaps that id to the stem form used by symbol prefixes.
        let file_id = make_id(&[path]);
        Self {
            path,
            source,
            stem,
            file_id: file_id.clone(),
            module_nid: file_id,
            seen: HashSet::new(),
            seen_edges: HashSet::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            raw_calls: Vec::new(),
            free_fns: HashMap::new(),
            types: HashMap::new(),
            bodies: Vec::new(),
            type_refs: Vec::new(),
        }
    }

    pub fn add_node(&mut self, id: &str, label: &str, line: usize) {
        if self.seen.insert(id.to_owned()) {
            self.nodes.push(Node {
                id: Arc::from(id.to_owned()),
                label: Arc::from(label.to_owned()),
                source_file: Arc::from(self.path.to_owned()),
                source_location: Some(format!("L{line}")),
                ..Node::default()
            });
        }
    }

    pub fn add_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        line: usize,
        context: Option<&str>,
    ) {
        let key = (source.to_owned(), target.to_owned(), relation.to_owned());
        if !self.seen_edges.insert(key) {
            return;
        }
        self.edges.push(Edge {
            source: Arc::from(source.to_owned()),
            target: Arc::from(target.to_owned()),
            relation: Arc::from(relation.to_owned()),
            confidence: Confidence::Extracted,
            source_file: Arc::from(self.path.to_owned()),
            source_location: Some(format!("L{line}")),
            context: context.map(str::to_owned),
            weight: Some(1.0),
            ..Edge::default()
        });
    }

    pub fn reg_type(&mut self, name: &str, nid: &str) {
        match self.types.get(name) {
            Some(Some(existing)) if existing != nid => {
                self.types.insert(name.to_owned(), None);
            }
            Some(_) => {}
            None => {
                self.types.insert(name.to_owned(), Some(nid.to_owned()));
            }
        }
    }

    pub fn add_free_fn(&mut self, name: &str, nid: &str) {
        let label = format!("{name}()");
        match self.free_fns.get(&label) {
            Some(_) => {
                self.free_fns.insert(label, None);
            }
            None => {
                self.free_fns.insert(label, Some(nid.to_owned()));
            }
        }
    }

    fn finish(self) -> FileExtraction {
        let ids: HashSet<&str> = self.nodes.iter().map(|node| node.id.as_ref()).collect();
        let edges = self
            .edges
            .into_iter()
            .filter(|edge| ids.contains(edge.source.as_ref()) && ids.contains(edge.target.as_ref()))
            .collect();
        FileExtraction {
            nodes: self.nodes,
            edges,
            raw_calls: self.raw_calls,
            ..FileExtraction::default()
        }
    }
}
