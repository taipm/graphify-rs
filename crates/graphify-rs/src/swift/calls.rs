// Ported from graphify/extractors/engine.py:15989-16188, graphify/extractors/engine.py:16846-16925
// and graphify/extractors/engine.py:17139-17348 and graphify/extractors/engine.py:4569-4623

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::builtins::LANGUAGE_GLOBALS;
use crate::schema::{Edge, RawCall};
use crate::swift::Extractor;
use crate::swift::names::{operand_tail, receiver_name};
use crate::syntax::{children, line, text};

pub fn extract(file: &Extractor) -> (Vec<Edge>, Vec<RawCall>) {
    let mut walker = CallWalker {
        file,
        labels: file.label_index(),
        edges: Vec::new(),
        raw_calls: Vec::new(),
        seen: HashSet::new(),
    };
    for (caller, body) in &file.bodies {
        walker.walk(*body, caller);
    }
    for (owner, init) in &file.initializers {
        walker.walk(*init, owner);
    }
    (walker.edges, walker.raw_calls)
}

struct CallWalker<'e, 't> {
    file: &'e Extractor<'t>,
    labels: HashMap<String, String>,
    edges: Vec<Edge>,
    raw_calls: Vec<RawCall>,
    seen: HashSet<(String, String)>,
}

impl<'e, 't> CallWalker<'e, 't> {
    fn walk(&mut self, node: Node<'t>, caller: &str) {
        if matches!(
            node.kind(),
            "function_declaration"
                | "protocol_function_declaration"
                | "init_declaration"
                | "deinit_declaration"
                | "subscript_declaration"
        ) {
            return;
        }
        if matches!(node.kind(), "call_expression" | "macro_invocation") {
            self.call(node, caller);
        }
        for child in children(node) {
            self.walk(child, caller);
        }
    }

    fn call(&mut self, node: Node<'t>, caller: &str) {
        let mut callee = None;
        let mut member = false;
        let mut receiver = None;
        let mut self_receiver = None;
        if node.kind() == "macro_invocation" {
            callee = children(node)
                .into_iter()
                .find(|child| child.kind() == "simple_identifier")
                .map(|child| text(child, self.file.source).to_owned());
        } else if let Some(first) = children(node).into_iter().next().map(operand_tail) {
            if first.kind() == "simple_identifier" {
                callee = Some(text(first, self.file.source).to_owned());
                self_receiver = Some("self");
            } else if first.kind() == "navigation_expression" {
                member = true;
                for child in children(first) {
                    if child.kind() != "navigation_suffix" {
                        continue;
                    }
                    callee = children(child)
                        .into_iter()
                        .find(|sub| sub.kind() == "simple_identifier")
                        .map(|sub| text(sub, self.file.source).to_owned());
                }
                if let Some(recv) = children(first).into_iter().next().map(operand_tail) {
                    receiver = receiver_name(recv, self.file.source);
                    if recv.kind() == "self_expression" {
                        self_receiver = Some("self");
                    } else if recv.kind() == "super_expression" {
                        self_receiver = Some("super");
                    }
                }
            }
        }
        let Some(callee) = callee.filter(|name| !name.is_empty()) else {
            return;
        };
        if !member && LANGUAGE_GLOBALS.contains(&callee.as_str()) {
            return;
        }
        let line = line(node);
        let target = if member && self_receiver.is_none() {
            None
        } else if self_receiver.is_some() {
            self.self_target(caller, &callee, self_receiver.unwrap_or("self"))
        } else {
            self.labels
                .get(&callee)
                .cloned()
                .filter(|id| self.file.source_backed(id))
        };
        if let Some(target) = target {
            self.emit(caller, &target, line);
            return;
        }
        self.raw_calls.push(RawCall {
            caller_nid: caller.to_owned(),
            callee,
            is_member_call: member,
            receiver,
            source_file: self.file.path.to_owned(),
            source_location: Some(format!("L{line}")),
            ..RawCall::default()
        });
    }

    fn self_target(&self, caller: &str, callee: &str, receiver: &str) -> Option<String> {
        let fallback = self.labels.get(callee).cloned();
        let Some(owner) = self.file.method_owner.get(caller) else {
            return if receiver == "super" { None } else { fallback };
        };
        let mut level = vec![owner.clone()];
        let mut seen = HashSet::new();
        let mut skip_own = receiver == "super";
        while !level.is_empty() {
            seen.extend(level.iter().cloned());
            if !skip_own {
                let hits: HashSet<String> = level
                    .iter()
                    .filter_map(|class| {
                        self.file
                            .methods
                            .get(&(class.clone(), callee.to_owned()))
                            .cloned()
                    })
                    .collect();
                if hits.len() == 1 {
                    return hits.into_iter().next();
                }
                if hits.len() > 1 {
                    return None;
                }
            }
            skip_own = false;
            let mut next = Vec::new();
            for class in &level {
                if let Some(bases) = self.file.bases.get(class) {
                    for base in bases {
                        if seen.insert(base.clone()) {
                            next.push(base.clone());
                        }
                    }
                }
            }
            level = next;
        }
        if fallback
            .as_ref()
            .is_some_and(|id| self.file.method_owner.contains_key(id))
            || receiver == "super"
        {
            None
        } else {
            fallback.filter(|id| self.file.source_backed(id))
        }
    }

    fn emit(&mut self, caller: &str, target: &str, line: usize) {
        if caller == target {
            return;
        }
        let pair = (caller.to_owned(), target.to_owned());
        if !self.seen.insert(pair) {
            return;
        }
        self.edges.push(Edge {
            source: caller.to_owned(),
            target: target.to_owned(),
            relation: "calls".to_owned(),
            context: Some("call".to_owned()),
            source_file: self.file.path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
}
