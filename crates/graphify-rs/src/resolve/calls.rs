// Ported from graphify/extract.py:15804-16150 and graphify/extract.py:16290-16505

use std::collections::{HashMap, HashSet};

use crate::build::fold_evidence;
use crate::builtins::LANGUAGE_GLOBALS;
use crate::discover::Language;
use crate::python::BUILTIN_NAMES;
use crate::resolve::crates::Crates;
use crate::resolve::paths::{file_name, language};
use crate::resolve::proximity::closest;
use crate::resolve::scope::functions_in_module;
use std::sync::Arc;

use crate::schema::{
    Confidence, Edge, Evidence, FileExtraction, FileType, Node, RawCall, RustUseKind,
};

pub fn resolve(corpus: &mut FileExtraction, crates: &Crates) {
    let mut resolver = CallResolver::new(corpus, crates);
    for raw_call in &corpus.raw_calls {
        resolver.resolve(raw_call);
    }
    let CallResolver {
        resolved, repeats, ..
    } = resolver;
    corpus.edges.extend(resolved);
    for (index, evidence) in repeats {
        if let Some(edge) = corpus.edges.get_mut(index) {
            fold_evidence(edge, [evidence].into_iter());
        }
    }
}

pub fn call_edge(raw_call: &RawCall, target: &str, confidence: Confidence) -> Edge {
    Edge {
        source: raw_call.caller_nid.clone(),
        target: Arc::from(target.to_owned()),
        relation: Arc::from("calls".to_owned()),
        context: Some("call".to_owned()),
        confidence,
        confidence_score: Some(score(confidence)),
        source_file: raw_call.source_file.clone(),
        source_location: raw_call.source_location.clone(),
        weight: Some(1.0),
        ..Edge::default()
    }
}

fn score(confidence: Confidence) -> f64 {
    match confidence {
        Confidence::Inferred => 0.85,
        Confidence::Extracted | Confidence::Ambiguous => confidence.default_score(),
    }
}

struct CallResolver<'c> {
    by_name: HashMap<&'c str, Vec<&'c Node>>,
    file_ids: HashMap<&'c str, &'c str>,
    imports: HashSet<(&'c str, &'c str)>,
    symbols: HashSet<(&'c str, &'c str)>,
    linked: HashSet<(&'c str, &'c str)>,
    call_like: HashSet<(&'c str, &'c str)>,
    call_edges: HashMap<(&'c str, &'c str), usize>,
    known_edges: usize,
    crates: &'c Crates,
    unresolved: &'c std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    resolved: Vec<Edge>,
    repeats: Vec<(usize, Evidence)>,
}

impl<'c> CallResolver<'c> {
    fn new(corpus: &'c FileExtraction, crates: &'c Crates) -> Self {
        let mut by_name: HashMap<&str, Vec<&Node>> = HashMap::new();
        let mut file_ids = HashMap::new();
        for node in &corpus.nodes {
            let name = node.label.trim_matches(['(', ')']).trim_start_matches('.');
            if !name.is_empty() && node.file_type != FileType::Rationale && !node.is_package() {
                by_name.entry(name).or_default().push(node);
            }
            if !node.source_file.is_empty() && node.label.as_ref() == file_name(&node.source_file) {
                file_ids
                    .entry(node.source_file.as_ref())
                    .or_insert(node.id.as_ref());
            }
        }
        let mut imports = HashSet::new();
        let mut symbols = HashSet::new();
        let mut linked = HashSet::new();
        let mut call_like = HashSet::new();
        let mut call_edges = HashMap::new();
        for (index, edge) in corpus.edges.iter().enumerate() {
            let pair = (edge.source.as_ref(), edge.target.as_ref());
            linked.insert(pair);
            if matches!(edge.relation.as_ref(), "calls" | "indirect_call") {
                call_like.insert(pair);
            }
            if edge.relation.as_ref() == "calls" {
                call_edges.entry(pair).or_insert(index);
            }
            if edge.relation.as_ref() == "imports" {
                symbols.insert(pair);
            }
            let binding = edge
                .rust_use
                .as_ref()
                .is_some_and(|import| import.kind == RustUseKind::Binding);
            if edge.relation.as_ref() == "imports_from" && !binding {
                imports.insert(pair);
            }
        }
        Self {
            by_name,
            file_ids,
            imports,
            symbols,
            linked,
            call_like,
            call_edges,
            known_edges: corpus.edges.len(),
            crates,
            unresolved: &corpus.python_unresolved,
            resolved: Vec::new(),
            repeats: Vec::new(),
        }
    }

    fn resolve(&mut self, raw_call: &'c RawCall) {
        let callee = raw_call.callee.as_ref();
        if raw_call.is_member_call || LANGUAGE_GLOBALS.contains(&callee) {
            return;
        }
        if raw_call.indirect && language(&raw_call.source_file) != Some(Language::Python) {
            return;
        }
        if language(&raw_call.source_file) == Some(Language::Python)
            && BUILTIN_NAMES.contains(&callee)
            && !raw_call.indirect
        {
            return;
        }
        let local = raw_call.python_local.as_deref().unwrap_or(callee);
        if !raw_call.indirect
            && self
                .unresolved
                .get(raw_call.source_file.as_ref())
                .is_some_and(|names| names.contains_key(local) || names.contains_key(callee))
        {
            return;
        }
        let Some(candidates) = self.by_name.get(callee) else {
            return;
        };
        if raw_call.is_scoped_call {
            let qualifier = raw_call.scope_qualifier.as_deref().unwrap_or_default();
            let survivors =
                functions_in_module(qualifier, candidates, &raw_call.source_file, self.crates);
            if let [target] = survivors.as_slice()
                && target.id != raw_call.caller_nid
                && self.linked.insert((&raw_call.caller_nid, &target.id))
            {
                let edge = call_edge(raw_call, &target.id, Confidence::Extracted);
                self.resolved.push(edge);
            }
            return;
        }
        let spoken = language(&raw_call.source_file);
        let candidates: Vec<&Node> = candidates
            .iter()
            .copied()
            .filter(|node| {
                let defined = language(&node.source_file);
                spoken.is_none() || defined.is_none() || defined == spoken
            })
            .filter(|node| {
                raw_call
                    .python_import_file
                    .as_deref()
                    .is_none_or(|file| node.source_file.as_ref() == file)
            })
            .collect();
        if let Some((target, confidence)) = self.choose(&candidates, raw_call) {
            if raw_call.indirect {
                self.link_indirect(raw_call, target);
            } else {
                self.link(raw_call, target, confidence);
            }
        }
    }

    fn choose(
        &self,
        candidates: &[&'c Node],
        raw_call: &RawCall,
    ) -> Option<(&'c Node, Confidence)> {
        let caller_file = self.file_ids.get(raw_call.source_file.as_ref()).copied();
        let imported = |node: &Node| {
            caller_file.is_some_and(|file| self.symbols.contains(&(file, node.id.as_ref())))
                || caller_file
                    .zip(self.file_ids.get(node.source_file.as_ref()).copied())
                    .is_some_and(|pair| self.imports.contains(&pair))
        };
        let python = language(&raw_call.source_file) == Some(Language::Python);
        let (target, confidence) = if let [target] = candidates {
            let cross_file = target.source_file != raw_call.source_file;
            let confidence = if imported(target) || (python && !cross_file) {
                Confidence::Extracted
            } else {
                Confidence::Inferred
            };
            (*target, confidence)
        } else {
            let symbol_matches: Vec<&Node> = candidates
                .iter()
                .copied()
                .filter(|node| {
                    caller_file.is_some_and(|file| self.symbols.contains(&(file, node.id.as_ref())))
                })
                .collect();
            if let [target] = symbol_matches.as_slice() {
                (*target, Confidence::Extracted)
            } else {
                let from_imports: Vec<&Node> = candidates
                    .iter()
                    .copied()
                    .filter(|node| imported(node))
                    .collect();
                let target = match from_imports.as_slice() {
                    [target] => target,
                    _ => closest(candidates, &raw_call.source_file)?,
                };
                let confidence = if from_imports.len() == 1
                    && caller_file
                        .is_some_and(|file| self.symbols.contains(&(file, target.id.as_ref())))
                {
                    Confidence::Extracted
                } else {
                    Confidence::Inferred
                };
                (target, confidence)
            }
        };
        if python
            && BUILTIN_NAMES.contains(&raw_call.callee.as_ref())
            && !caller_file.is_some_and(|file| self.symbols.contains(&(file, target.id.as_ref())))
        {
            return None;
        }
        (!target.source_file.is_empty()).then_some((target, confidence))
    }

    fn link_indirect(&mut self, raw_call: &'c RawCall, target: &'c Node) {
        if !target.callable || target.callable_class || target.id == raw_call.caller_nid {
            return;
        }
        let pair = (raw_call.caller_nid.as_ref(), target.id.as_ref());
        if !self.call_like.insert(pair) {
            return;
        }
        self.linked.insert(pair);
        let mut edge = call_edge(raw_call, &target.id, Confidence::Inferred);
        edge.relation = Arc::from("indirect_call");
        edge.context = raw_call.context.clone();
        self.resolved.push(edge);
    }

    fn link(&mut self, raw_call: &'c RawCall, target: &'c Node, confidence: Confidence) {
        let pair = (raw_call.caller_nid.as_ref(), target.id.as_ref());
        if pair.0 == pair.1 {
            return;
        }
        let mut edge = call_edge(raw_call, &target.id, confidence);
        let python_extracted = language(&raw_call.source_file) == Some(Language::Python)
            && confidence == Confidence::Extracted;
        // Import resolution records the call before this pass, without a score.
        // The raw-call pass then folds the same site again. The winner still has
        // no score, so the scored repeat stays in also_seen (extract.py:6572-6581
        // and extractors/resolution.py:1671-1694).
        if self.linked.insert(pair) {
            let is_rust = language(&raw_call.source_file) == Some(Language::Rust);
            if is_rust && !target.label.ends_with(')') {
                edge.relation = Arc::from("references");
                edge.context = Some("constructor".to_owned());
            } else {
                self.call_edges
                    .insert(pair, self.known_edges + self.resolved.len());
            }
            let index = self.known_edges + self.resolved.len();
            if python_extracted {
                edge.confidence_score = None;
                self.repeats.push((
                    index,
                    Evidence {
                        confidence,
                        confidence_score: Some(score(confidence)),
                        source_file: raw_call.source_file.to_string(),
                        source_location: raw_call.source_location.clone(),
                    },
                ));
            }
            self.resolved.push(edge);
        } else if let Some(&index) = self.call_edges.get(&pair) {
            self.repeats.push((
                index,
                Evidence {
                    confidence,
                    confidence_score: edge.confidence_score,
                    source_file: edge.source_file.to_string(),
                    source_location: edge.source_location,
                },
            ));
        }
    }
}
