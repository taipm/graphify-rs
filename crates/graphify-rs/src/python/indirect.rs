// Ported from graphify/extractors/engine.py:15586-15857 and graphify/extractors/engine.py:17617-17857
// and graphify/extractors/engine.py:18132-18163

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::python::Extractor;
use crate::python::scope::{
    ComprehensionTargets, ScopeCache, enclosing_locals, local_names, module_bound_names,
};
use crate::schema::{Confidence, Edge, RawCall};
use crate::syntax::{children, field_text, line, named_children, text};

pub fn extract(file: &Extractor, calls: &[Edge], direct: &[RawCall]) -> (Vec<Edge>, Vec<RawCall>) {
    let mut walker = IndirectWalker::new(file, calls, direct);
    for (caller, body) in &file.bodies {
        walker.walk(*body, caller);
    }
    walker.module();
    (walker.edges, walker.raw_calls)
}

struct IndirectWalker<'e, 't> {
    file: &'e Extractor<'t>,
    locals: std::collections::HashMap<String, HashSet<String>>,
    edges: Vec<Edge>,
    raw_calls: Vec<RawCall>,
    seen: HashSet<(String, String, String)>,
    called: HashMap<(&'e str, &'e str), usize>,
    raw_called: HashMap<(&'e str, &'e str), usize>,
    callable: HashMap<&'e str, bool>,
    scope_cache: ScopeCache,
}

impl<'e, 't> IndirectWalker<'e, 't> {
    fn new(file: &'e Extractor<'t>, calls: &'e [Edge], direct: &'e [RawCall]) -> Self {
        let mut called = HashMap::new();
        for edge in calls.iter().filter(|edge| edge.relation == "calls") {
            let line = location_line(edge.source_location.as_deref());
            called
                .entry((edge.source.as_str(), edge.target.as_str()))
                .and_modify(|seen: &mut usize| *seen = (*seen).min(line))
                .or_insert(line);
        }
        let mut raw_called = HashMap::new();
        for raw in direct
            .iter()
            .filter(|raw| !raw.indirect && !raw.is_member_call)
        {
            let line = location_line(raw.source_location.as_deref());
            raw_called
                .entry((raw.caller_nid.as_str(), raw.callee.as_str()))
                .and_modify(|seen: &mut usize| *seen = (*seen).min(line))
                .or_insert(line);
        }
        let callable = file
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node.callable && !node.callable_class))
            .collect();
        Self {
            file,
            locals: std::collections::HashMap::new(),
            edges: Vec::new(),
            raw_calls: Vec::new(),
            seen: HashSet::new(),
            called,
            raw_called,
            callable,
            scope_cache: ScopeCache::default(),
        }
    }

    fn walk(&mut self, node: Node<'t>, caller: &str) {
        if node.kind() == "function_definition" {
            return;
        }
        match node.kind() {
            "call" => {
                self.arguments(node, caller);
                self.getattr(node, caller);
            }
            "dictionary" | "list" | "set" | "tuple" => self.collection(node, caller),
            "assignment" => {
                for ident in value_idents(node.child_by_field_name("right")) {
                    self.reference(ident, caller, "assignment");
                }
            }
            "return_statement" => {
                let value = named_children(node).into_iter().next();
                for ident in value_idents(value) {
                    self.reference(ident, caller, "return");
                }
            }
            _ => {}
        }
        let mut cursor = node.walk();
        if cursor.goto_first_child() {
            loop {
                self.walk(cursor.node(), caller);
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
    }

    fn module(&mut self) {
        let bound = module_bound_names(self.file.tree_root, self.file.source)
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.locals.insert(self.file.file_id.clone(), bound);
        self.scan_module(self.file.tree_root);
    }

    fn scan_module(&mut self, node: Node<'t>) {
        if matches!(node.kind(), "function_definition" | "class_definition") {
            return;
        }
        let caller = self.file.file_id.clone();
        match node.kind() {
            "dictionary" | "list" | "set" | "tuple" => self.collection(node, &caller),
            "assignment" => {
                for ident in value_idents(node.child_by_field_name("right")) {
                    self.reference(ident, &caller, "assignment");
                }
            }
            "call" => self.getattr(node, &caller),
            _ => {}
        }
        for child in children(node) {
            self.scan_module(child);
        }
    }

    fn arguments(&mut self, node: Node<'t>, caller: &str) {
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        for argument in children(arguments) {
            let ident = if argument.kind() == "keyword_argument" {
                argument.child_by_field_name("value")
            } else {
                Some(argument)
            };
            if let Some(ident) = ident.filter(|ident| ident.kind() == "identifier") {
                self.reference(ident, caller, "argument");
            }
        }
    }

    fn getattr(&mut self, node: Node<'t>, caller: &str) {
        let Some(function) = node.child_by_field_name("function") else {
            return;
        };
        if function.kind() != "identifier" || text(function, self.file.source) != "getattr" {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let positional: Vec<Node> = named_children(arguments)
            .into_iter()
            .filter(|child| child.kind() != "keyword_argument" && child.kind() != "comment")
            .collect();
        let Some(name_node) = positional.get(1).copied() else {
            return;
        };
        if name_node.kind() != "string"
            || children(name_node)
                .into_iter()
                .any(|child| child.kind() == "interpolation")
        {
            return;
        }
        let Some(content) = children(name_node)
            .into_iter()
            .find(|child| child.kind() == "string_content")
        else {
            return;
        };
        self.emit_name(
            text(content, self.file.source),
            content,
            caller,
            "getattr",
            false,
        );
    }

    fn collection(&mut self, node: Node<'t>, caller: &str) {
        if node.kind() == "dictionary" {
            for pair in children(node) {
                if pair.kind() != "pair" {
                    continue;
                }
                if let Some(value) = pair.child_by_field_name("value") {
                    self.collection_value(value, caller);
                }
            }
        } else {
            for child in children(node) {
                self.collection_value(child, caller);
            }
        }
    }

    fn collection_value(&mut self, value: Node<'t>, caller: &str) {
        if value.kind() == "identifier" {
            self.reference(value, caller, "collection");
        } else if value.kind() == "attribute" {
            self.member(value, caller);
        }
    }

    fn member(&mut self, attr: Node<'t>, caller: &str) {
        let Some(object) = attr.child_by_field_name("object") else {
            return;
        };
        if object.kind() != "identifier" {
            return;
        }
        let receiver = text(object, self.file.source);
        if matches!(receiver, "self" | "cls") || self.is_local(caller, receiver) {
            return;
        }
        let Some(callee) = field_text(attr, "attribute", self.file.source) else {
            return;
        };
        self.raw_calls.push(RawCall {
            caller_nid: caller.to_owned(),
            callee: callee.to_owned(),
            is_member_call: true,
            indirect: true,
            receiver: Some(receiver.to_owned()),
            context: Some("collection".to_owned()),
            source_file: self.file.path.to_owned(),
            source_location: Some(format!("L{}", line(attr))),
            ..RawCall::default()
        });
    }

    fn reference(&mut self, ident: Node<'t>, caller: &str, context: &str) {
        let written = text(ident, self.file.source);
        if matches!(written, "self" | "cls")
            || self.is_local(caller, written)
            || comprehension_binds(ident, written, self.file.source)
        {
            return;
        }
        self.emit_name(written, ident, caller, context, true);
    }

    fn emit_name(
        &mut self,
        written: &str,
        loc: Node<'t>,
        caller: &str,
        context: &str,
        rewrite: bool,
    ) {
        let name = if rewrite {
            self.file.imported_name(written)
        } else {
            written
        };
        let line = line(loc);
        if !self
            .seen
            .insert((caller.to_owned(), name.to_owned(), context.to_owned()))
        {
            return;
        }
        if let Some(target) = lookup(self.file, caller, name) {
            let callable = self.callable.get(target.as_str()).copied().unwrap_or(false);
            // Upstream records a resolved direct-call pair while walking the
            // body, then skips a later by-name reference to that same target.
            // A member call such as `server.list_tools()` is not that pair, and
            // a call that appears after the reference has not been seen yet
            // (engine.py:15638, 17303).
            let already_called = self
                .called
                .get(&(caller, target.as_str()))
                .is_some_and(|seen| *seen <= line)
                || self
                    .raw_called
                    .get(&(caller, name))
                    .is_some_and(|seen| *seen <= line);
            if callable && target != caller && !already_called {
                self.edges.push(Edge {
                    source: caller.to_owned(),
                    target,
                    relation: "indirect_call".to_owned(),
                    context: Some(context.to_owned()),
                    confidence: Confidence::Inferred,
                    confidence_score: Some(0.85),
                    source_file: self.file.path.to_owned(),
                    source_location: Some(format!("L{line}")),
                    weight: Some(1.0),
                    ..Edge::default()
                });
            }
        } else {
            let mut raw = RawCall {
                caller_nid: caller.to_owned(),
                callee: written.to_owned(),
                indirect: true,
                context: Some(context.to_owned()),
                source_file: self.file.path.to_owned(),
                source_location: Some(format!("L{line}")),
                ..RawCall::default()
            };
            self.file.stamp_raw(written, &mut raw);
            self.raw_calls.push(raw);
        }
    }

    fn is_local(&mut self, caller: &str, name: &str) -> bool {
        if !self.locals.contains_key(caller) {
            let _ = self.locals(caller);
        }
        self.locals
            .get(caller)
            .is_some_and(|locals| locals.contains(name))
    }

    fn locals(&mut self, caller: &str) -> HashSet<String> {
        if self.locals.contains_key(caller) {
            return HashSet::new();
        }
        let mut locals: HashSet<String> = self
            .file
            .function_node(caller)
            .map(|node| local_names(node, self.file.source, ComprehensionTargets::Exclude))
            .unwrap_or_default()
            .into_iter()
            .map(str::to_owned)
            .collect();
        locals.extend(enclosing_locals(
            caller,
            self.file.source,
            |id| self.file.function_node(id),
            &self.file.scope_parents,
            &self.file.lexical,
            &mut self.scope_cache,
        ));
        self.locals.insert(caller.to_owned(), locals.clone());
        locals
    }
}

fn lookup(file: &Extractor, caller: &str, name: &str) -> Option<String> {
    let mut scope = Some(caller);
    while let Some(current) = scope {
        if let Some(id) = file.lexical.get(current).and_then(|names| names.get(name)) {
            return Some(id.clone());
        }
        scope = file.scope_parents.get(current).map(String::as_str);
    }
    file.file_label(name)
}

fn location_line(location: Option<&str>) -> usize {
    location
        .and_then(|location| location.strip_prefix('L'))
        .and_then(|line| line.parse().ok())
        .unwrap_or(0)
}

fn comprehension_binds(node: Node, name: &str, source: &str) -> bool {
    let mut current = node;
    while let Some(parent) = current.parent() {
        if matches!(
            parent.kind(),
            "list_comprehension"
                | "set_comprehension"
                | "dictionary_comprehension"
                | "generator_expression"
        ) {
            for child in children(parent) {
                if child.kind() == "for_in_clause"
                    && child.child_by_field_name("left").is_some_and(|left| {
                        text(left, source) == name || contains_name(left, name, source)
                    })
                {
                    return true;
                }
            }
        }
        if matches!(parent.kind(), "function_definition" | "lambda") {
            break;
        }
        current = parent;
    }
    false
}

fn contains_name(node: Node, name: &str, source: &str) -> bool {
    if node.kind() == "identifier" {
        return text(node, source) == name;
    }
    children(node)
        .into_iter()
        .any(|child| contains_name(child, name, source))
}

fn value_idents(value: Option<Node>) -> Vec<Node> {
    let Some(value) = value else {
        return Vec::new();
    };
    if value.kind() == "identifier" {
        return vec![value];
    }
    if value.kind() == "expression_list" {
        return children(value)
            .into_iter()
            .filter(|child| child.kind() == "identifier")
            .collect();
    }
    Vec::new()
}
