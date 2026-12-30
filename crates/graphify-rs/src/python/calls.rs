// Ported from graphify/extractors/engine.py:15246-15297 and graphify/extractors/engine.py:16690-17452

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::python::Extractor;
use crate::python::names::BUILTIN_NAMES;
use crate::python::receiver::{ImportRoot, ModuleInstances, ReceiverGuard};
use crate::python::scope::{ComprehensionTargets, local_names};
use crate::python::shadow::Scopes;
use crate::python::typing::{class_ref, local_types, self_attribute_types};
use crate::schema::{Confidence, Edge, RawCall};
use crate::syntax::{children, field_text, line, text};

pub fn extract(file: &Extractor) -> (Vec<Edge>, Vec<RawCall>) {
    let mut walker = CallWalker::new(file);
    for (caller, body) in &file.bodies {
        walker.walk(*body, caller);
    }
    (walker.edges, walker.raw_calls)
}

struct CallWalker<'e, 't> {
    file: &'e Extractor<'t>,
    locals: HashMap<String, HashSet<&'t str>>,
    types: HashMap<String, HashMap<&'t str, crate::python::typing::LocalType<'t>>>,
    scopes: Scopes<'t>,
    guard: ReceiverGuard<'t>,
    instances: ModuleInstances<'t>,
    edges: Vec<Edge>,
    raw_calls: Vec<RawCall>,
    seen: HashSet<(String, String)>,
}

impl<'e, 't> CallWalker<'e, 't> {
    fn new(file: &'e Extractor<'t>) -> Self {
        Self {
            file,
            locals: HashMap::new(),
            types: HashMap::new(),
            scopes: Scopes::new(file.tree_root, file.source),
            guard: ReceiverGuard::new(file.tree_root, file.source),
            instances: ModuleInstances::new(file.tree_root, file.source),
            edges: Vec::new(),
            raw_calls: Vec::new(),
            seen: HashSet::new(),
        }
    }

    fn walk(&mut self, node: Node<'t>, caller: &str) {
        if node.kind() == "function_definition" {
            return;
        }
        if node.kind() == "block" || node.kind() == "module" {
            let locals = self.types(caller);
            let _ = self_attribute_types(node, self.file.source, &locals);
        }
        if node.kind() == "call" {
            self.call(node, caller);
            self.indirect_args(node, caller);
        }
        for child in children(node) {
            self.walk(child, caller);
        }
    }

    fn call(&mut self, node: Node<'t>, caller: &str) {
        let Some(function) = node.child_by_field_name("function") else {
            return;
        };
        let line = line(node);
        match function.kind() {
            "identifier" => {
                let written = text(function, self.file.source);
                let callee = self.file.imported_name(written);
                if BUILTIN_NAMES.contains(&callee) {
                    return;
                }
                if self.locals(caller).contains(written) {
                    return;
                }
                if let Some(target) = self.lookup(caller, callee) {
                    self.emit(caller, &target, line);
                } else {
                    self.raw_calls.push(RawCall {
                        caller_nid: caller.to_owned(),
                        callee: callee.to_owned(),
                        source_file: self.file.path.to_owned(),
                        source_location: Some(format!("L{line}")),
                        ..RawCall::default()
                    });
                }
            }
            "attribute" => {
                let Some(callee) = field_text(function, "attribute", self.file.source) else {
                    return;
                };
                let object = function.child_by_field_name("object");
                let receiver = object
                    .filter(|object| object.kind() == "identifier")
                    .map(|object| text(object, self.file.source));
                if matches!(receiver, Some("self" | "cls" | "super"))
                    && let Some(target) = self.self_method(caller, callee)
                {
                    self.emit(caller, &target, line);
                    return;
                }
                if object.is_some_and(|object| object.kind() == "call")
                    && let Some(ctor) =
                        object.and_then(|object| object.child_by_field_name("function"))
                    && let Some(class) = class_ref(ctor, self.file.source)
                    && let Some(target) = self.method_of_class(class, callee)
                {
                    self.emit(caller, &target, line);
                    return;
                }
                let receiver_type = receiver.and_then(|name| {
                    self.types(caller)
                        .get(name)
                        .and_then(|local| local.class())
                        .map(str::to_owned)
                });
                if let Some(class) = receiver_type.as_deref()
                    && let Some(target) = self.method_of_class(class, callee)
                {
                    self.edges.push(self.file.call_edge(
                        caller,
                        &target,
                        line,
                        Confidence::Inferred,
                    ));
                    return;
                }
                let local = receiver.is_some_and(|name| {
                    self.locals(caller).contains(name)
                        || self.scopes.is_bound_locally(node, name)
                        || self.scopes.is_parameter(node, name)
                        || self.scopes.is_lambda_parameter(node, name)
                });
                let shadowed = receiver.map(|name| {
                    let imported = self.guard.is_import(node, name, ImportRoot::Module)
                        || self.guard.is_import(node, name, ImportRoot::Package);
                    let _ = (
                        self.scopes.is_locally_imported(node, name),
                        self.scopes.hides_constructor(node, name),
                        crate::python::scope::is_import(node),
                        crate::python::scope::local_import_names(node, self.file.source),
                        self.scopes.constructor_origin(node, name),
                    );
                    !imported
                });
                let instance = receiver.and_then(|name| self.instances.class_of(node, name));
                let receiver_type = receiver_type.or_else(|| instance.map(str::to_owned));
                self.raw_calls.push(RawCall {
                    caller_nid: caller.to_owned(),
                    callee: callee.to_owned(),
                    is_member_call: true,
                    receiver: receiver.map(str::to_owned),
                    receiver_type,
                    python_receiver_local: local,
                    python_receiver_shadowed: shadowed,
                    source_file: self.file.path.to_owned(),
                    source_location: Some(format!("L{line}")),
                    ..RawCall::default()
                });
            }
            _ => {}
        }
    }

    fn indirect_args(&mut self, node: Node<'t>, caller: &str) {
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        for argument in children(arguments) {
            let ident = if argument.kind() == "keyword_argument" {
                argument.child_by_field_name("value")
            } else {
                Some(argument)
            };
            let Some(ident) = ident.filter(|ident| ident.kind() == "identifier") else {
                continue;
            };
            let written = text(ident, self.file.source);
            if matches!(written, "self" | "cls") || self.locals(caller).contains(written) {
                continue;
            }
            let name = self.file.imported_name(written);
            let line = line(ident);
            if let Some(target) = self.lookup(caller, name) {
                let callable = self
                    .file
                    .nodes
                    .iter()
                    .find(|node| node.id == target)
                    .is_some_and(|node| node.callable && !node.callable_class);
                if callable && target != caller {
                    self.edges.push(Edge {
                        source: caller.to_owned(),
                        target,
                        relation: "indirect_call".to_owned(),
                        context: Some("argument".to_owned()),
                        confidence: Confidence::Inferred,
                        confidence_score: Some(0.85),
                        source_file: self.file.path.to_owned(),
                        source_location: Some(format!("L{line}")),
                        weight: Some(1.0),
                        ..Edge::default()
                    });
                }
            } else {
                self.raw_calls.push(RawCall {
                    caller_nid: caller.to_owned(),
                    callee: name.to_owned(),
                    indirect: true,
                    context: Some("argument".to_owned()),
                    source_file: self.file.path.to_owned(),
                    source_location: Some(format!("L{line}")),
                    ..RawCall::default()
                });
            }
        }
    }

    fn lookup(&self, caller: &str, name: &str) -> Option<String> {
        let mut scope = Some(caller);
        while let Some(current) = scope {
            if let Some(id) = self
                .file
                .lexical
                .get(current)
                .and_then(|names| names.get(name))
            {
                return Some(id.clone());
            }
            scope = self.file.scope_parents.get(current).map(String::as_str);
        }
        if let Some(id) = self.file.free.get(name) {
            return Some(id.clone());
        }
        self.file.classes.get(name).cloned()
    }

    fn self_method(&self, caller: &str, name: &str) -> Option<String> {
        let owner = self.file.method_owner(caller)?;
        self.file
            .methods
            .get(&(owner.to_owned(), name.to_owned()))
            .cloned()
    }

    fn method_of_class(&self, class: &str, name: &str) -> Option<String> {
        let owner = self.file.classes.get(class)?;
        self.file
            .methods
            .get(&(owner.clone(), name.to_owned()))
            .cloned()
    }

    fn emit(&mut self, caller: &str, target: &str, line: usize) {
        if !self.seen.insert((caller.to_owned(), target.to_owned())) {
            return;
        }
        self.edges.push(
            self.file
                .call_edge(caller, target, line, Confidence::Extracted),
        );
    }

    fn locals(&mut self, caller: &str) -> HashSet<&'t str> {
        if let Some(locals) = self.locals.get(caller) {
            return locals.clone();
        }
        let locals = self
            .file
            .function_node(caller)
            .map(|node| local_names(node, self.file.source, ComprehensionTargets::Exclude))
            .unwrap_or_default();
        self.locals.insert(caller.to_owned(), locals.clone());
        locals
    }

    fn types(&mut self, caller: &str) -> HashMap<&'t str, crate::python::typing::LocalType<'t>> {
        if let Some(types) = self.types.get(caller) {
            return types.clone();
        }
        let types = self
            .file
            .function_node(caller)
            .map(|node| local_types(node, self.file.source))
            .unwrap_or_default();
        self.types.insert(caller.to_owned(), types.clone());
        types
    }
}
