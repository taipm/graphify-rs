// Ported from graphify/extract.py:11311-11547

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::resolve::calls::call_edge;
use crate::resolve::crates::Crates;
use crate::resolve::members::{MethodIndex, called_pairs, edge_targets, method_index, sole_method};
use crate::resolve::paths::file_name;
use crate::resolve::scope::{is_module_file, segments};
use crate::schema::{Confidence, Edge, FileExtraction, Node, RawCall, RustReceiver};
use crate::syntax::starts_uppercase;

pub fn resolve(corpus: &FileExtraction, crates: &Crates) -> Vec<Edge> {
    let types = TypeIndex::new(corpus, crates);
    let mut called = called_pairs(corpus);
    let mut resolved = Vec::new();
    for raw_call in &corpus.raw_calls {
        let qualifier = match &raw_call.rust_receiver {
            Some(RustReceiver::Literal { qualifier }) => qualifier,
            Some(_) => continue,
            None => match &raw_call.scope_qualifier {
                Some(qualifier) => qualifier,
                None => continue,
            },
        };
        let owners = types.owners(qualifier, &raw_call.source_file);
        let owners = owners.iter().map(|node| node.id.as_ref());
        if let Some(target) = sole_method(&types.methods, owners, &raw_call.callee)
            && target != raw_call.caller_nid.as_ref()
            && called.insert((&raw_call.caller_nid, target))
        {
            resolved.push(call_edge(raw_call, target, Confidence::Extracted));
        }
    }

    let mut called_by: HashMap<&str, Vec<&str>> = HashMap::new();
    for (caller, target) in &called {
        called_by.entry(caller).or_default().push(target);
    }
    for raw_call in &corpus.raw_calls {
        let callees = called_by
            .get(raw_call.caller_nid.as_ref())
            .map(Vec::as_slice);
        if let Some(target) = types.chained_method(raw_call, callees.unwrap_or_default())
            && target != raw_call.caller_nid.as_ref()
            && called.insert((&raw_call.caller_nid, target))
        {
            resolved.push(call_edge(raw_call, target, Confidence::Inferred));
        }
    }
    resolved
}

type TypeKey<'c> = (Option<&'c Path>, &'c str);

struct TypeIndex<'c> {
    nodes: HashMap<&'c str, &'c Node>,
    labelled: HashMap<TypeKey<'c>, Vec<&'c Node>>,
    contained: HashSet<&'c str>,
    methods: MethodIndex<'c>,
    file_ids: HashMap<&'c str, &'c str>,
    imports: HashSet<(&'c str, &'c str)>,
    crates: &'c Crates,
}

impl<'c> TypeIndex<'c> {
    fn new(corpus: &'c FileExtraction, crates: &'c Crates) -> Self {
        let mut labelled: HashMap<TypeKey, Vec<&Node>> = HashMap::new();
        let mut file_ids = HashMap::new();
        for node in &corpus.nodes {
            let file = node.source_file.as_ref();
            if file.ends_with(".rs") {
                let key = (crates.root(file), node.label.as_ref());
                labelled.entry(key).or_default().push(node);
                if node.label.as_ref() == file_name(file) {
                    file_ids.insert(file, node.id.as_ref());
                }
            }
        }
        Self {
            nodes: corpus
                .nodes
                .iter()
                .map(|node| (node.id.as_ref(), node))
                .collect(),
            labelled,
            contained: edge_targets(corpus, "contains"),
            methods: method_index(corpus),
            file_ids,
            imports: corpus
                .edges
                .iter()
                .filter(|edge| edge.relation.as_ref() == "imports_from")
                .map(|edge| (edge.source.as_ref(), edge.target.as_ref()))
                .collect(),
            crates,
        }
    }

    fn named<'s>(&'s self, name: &'s str, file: &'s str) -> &'s [&'c Node] {
        self.labelled
            .get(&(self.crates.root(file), name))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    fn declarations(&self, named: &[&'c Node]) -> Vec<&'c Node> {
        named
            .iter()
            .copied()
            .filter(|node| self.contained.contains(node.id.as_ref()))
            .collect()
    }

    fn owners(&self, qualifier: &str, caller_file: &str) -> Vec<&'c Node> {
        let segments = segments(qualifier);
        let Some((name, modules)) = segments
            .split_last()
            .filter(|(name, _)| starts_uppercase(name) && **name != "Self")
        else {
            return Vec::new();
        };
        let named = self.named(name, caller_file);
        let declarations = self.declarations(named);
        if modules.is_empty() {
            return match declarations.as_slice() {
                [declaration] if self.is_visible(declaration, caller_file) => named.to_vec(),
                _ => Vec::new(),
            };
        }
        let matching: Vec<&Node> = declarations
            .iter()
            .copied()
            .filter(|node| is_module_file(modules, &node.source_file))
            .collect();
        match matching.as_slice() {
            [_] if declarations.len() == 1 => named.to_vec(),
            [declaration] => in_file(named, &declaration.source_file),
            _ => Vec::new(),
        }
    }

    fn is_visible(&self, declaration: &Node, caller_file: &str) -> bool {
        let file = declaration.source_file.as_ref();
        let imported = |target: &str| {
            self.file_ids
                .get(caller_file)
                .is_some_and(|importer| self.imports.contains(&(*importer, target)))
        };
        file == caller_file
            || imported(&declaration.id)
            || self.file_ids.get(file).is_some_and(|id| imported(id))
    }

    fn chained_method(&self, raw_call: &'c RawCall, callees: &[&'c str]) -> Option<&'c str> {
        let Some(RustReceiver::Factory { callee, qualifier }) = &raw_call.rust_receiver else {
            return None;
        };
        let file = raw_call.source_file.as_ref();
        let factory = if let Some(qualifier) = qualifier {
            let owners = self.owners(qualifier, file);
            let owners = owners.iter().map(|node| node.id.as_ref());
            sole_method(&self.methods, owners, callee)?
        } else {
            let named: BTreeSet<&str> = callees
                .iter()
                .copied()
                .filter(|id| {
                    self.nodes
                        .get(id)
                        .is_some_and(|node| node.label.trim_matches(['(', ')']) == callee)
                })
                .collect();
            named.first().copied().filter(|_| named.len() == 1)?
        };
        let factory = self.nodes.get(factory)?;
        let named = self.named(factory.rust_ret.as_deref()?, file);
        let declarations = self.declarations(named);
        let owners = match declarations.len() {
            0 => return None,
            1 => named.to_vec(),
            _ if in_file(&declarations, &factory.source_file).len() == 1 => {
                in_file(named, &factory.source_file)
            }
            _ => return None,
        };
        let owners = owners.iter().map(|node| node.id.as_ref());
        sole_method(&self.methods, owners, &raw_call.callee)
    }
}

fn in_file<'c>(nodes: &[&'c Node], file: &str) -> Vec<&'c Node> {
    nodes
        .iter()
        .copied()
        .filter(|node| node.source_file.as_ref() == file)
        .collect()
}
