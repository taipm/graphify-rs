// Ported from graphify/extractors/engine.py:4983-5215

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::python::scope::{Names, import_bound_names, parameter_names};
use crate::syntax::{
    ancestors, child_of_kind, field_text, fields, is_identifier, named_children, text,
};

const NAMESPACE_MUTATORS: [&str; 7] = [
    "exec", "eval", "globals", "locals", "vars", "setattr", "delattr",
];

#[derive(Debug, Default)]
struct ScopeFacts<'t> {
    bound: Names<'t>,
    plain_imports: HashMap<&'t str, usize>,
    is_unsafe: bool,
}

/// Proves that a receiver can only mean one module-level binding.
#[derive(Debug)]
pub struct ReceiverGuard<'t> {
    source: &'t str,
    rebinds_dynamically: bool,
    proven: Option<HashMap<&'t str, HashSet<usize>>>,
    scopes: HashMap<usize, ScopeFacts<'t>>,
}

impl<'t> ReceiverGuard<'t> {
    pub fn new(root: Node<'t>, source: &'t str) -> Self {
        Self {
            source,
            rebinds_dynamically: rebinds_dynamically(root, source),
            proven: None,
            scopes: HashMap::new(),
        }
    }

    pub fn import_kind(&mut self, node: Node<'t>, receiver: &str) -> (bool, bool) {
        let module = std::cell::Cell::new(false);
        let package = std::cell::Cell::new(false);
        let named = self.names_the_module_binding(node, receiver, |facts| {
            let imports = facts.plain_imports.get(receiver).copied().unwrap_or(0);
            module.set(imports == 1);
            package.set(imports > 0);
            module.get() || package.get()
        });
        if named {
            (module.get(), package.get())
        } else {
            (false, false)
        }
    }

    fn is_proven(&mut self, node: Node<'t>, name: &str) -> bool {
        let is_known = self
            .proven
            .as_ref()
            .is_some_and(|proven| proven.contains_key(name));
        self.names_the_module_binding(node, name, |facts| {
            is_known && !facts.plain_imports.contains_key(name)
        })
    }

    fn names_the_module_binding(
        &mut self,
        node: Node<'t>,
        name: &str,
        accepts_module: impl Fn(&ScopeFacts) -> bool,
    ) -> bool {
        for scope in std::iter::once(node).chain(ancestors(node)) {
            let is_module = scope.kind() == "module";
            if !is_module && !crate::python::scope::is_scope(scope) {
                continue;
            }
            if !self.scopes.contains_key(&scope.id()) {
                let facts = self.scan(scope);
                self.scopes.insert(scope.id(), facts);
            }
            let Some(facts) = self.scopes.get(&scope.id()) else {
                return false;
            };
            if facts.is_unsafe || facts.bound.contains(name) {
                return false;
            }
            if is_module {
                return accepts_module(facts);
            }
        }
        false
    }

    fn scan(&self, scope: Node<'t>) -> ScopeFacts<'t> {
        let is_module = scope.kind() == "module";
        let mut facts = ScopeFacts {
            is_unsafe: scope.has_error()
                || scope.child_by_field_name("type_parameters").is_some()
                || (is_module && self.rebinds_dynamically),
            ..ScopeFacts::default()
        };
        if matches!(scope.kind(), "function_definition" | "lambda") {
            facts.bound = parameter_names(scope, self.source);
        }
        let body = if is_module {
            Some(scope)
        } else {
            scope.child_by_field_name("body")
        };
        let Some(body) = body else {
            facts.is_unsafe = true;
            return facts;
        };
        let mut pending = vec![body];
        while let Some(parent) = pending.pop() {
            for child in named_children(parent) {
                if self.record(&mut facts, scope, parent, child) {
                    pending.push(child);
                }
            }
        }
        facts
    }

    fn bind(
        &self,
        facts: &mut ScopeFacts<'t>,
        scope: Node<'t>,
        binding: Node<'t>,
        names: impl IntoIterator<Item = &'t str>,
    ) {
        let is_module = scope.kind() == "module";
        facts.bound.extend(names.into_iter().filter(|name| {
            let proven = self.proven.as_ref().and_then(|proven| proven.get(name));
            !(is_module && proven.is_some_and(|nodes| nodes.contains(&binding.id())))
        }));
    }

    fn record(
        &self,
        facts: &mut ScopeFacts<'t>,
        scope: Node<'t>,
        parent: Node<'t>,
        node: Node<'t>,
    ) -> bool {
        let mut targets = Names::new();
        let mut is_understood = true;
        match node.kind() {
            "function_definition" | "class_definition" => {
                match field_text(node, "name", self.source) {
                    Some(name) => self.bind(facts, scope, node, [name]),
                    None => facts.is_unsafe = true,
                }
                return false;
            }
            "lambda" => return false,
            "global_statement" | "nonlocal_statement" | "match_statement" | "ERROR" => {
                facts.is_unsafe = true;
                return false;
            }
            "import_statement" | "import_from_statement" => {
                self.record_import(facts, scope, parent, node);
                return false;
            }
            "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
                let left = node.child_by_field_name("left");
                is_understood = self.target_names(left, &mut targets);
                self.bind(facts, scope, node, targets.drain());
            }
            "type_alias_statement" => {
                let name = field_text(node, "left", self.source).unwrap_or_default();
                let name = name.split('[').next().unwrap_or(name).trim();
                is_understood = is_identifier(name);
                targets.insert(name);
            }
            "named_expression" => {
                is_understood = self.target_names(node.child_by_field_name("name"), &mut targets);
            }
            "with_item" => {
                let value = node.child_by_field_name("value");
                let alias = value
                    .filter(|value| value.kind() == "as_pattern")
                    .and_then(|pattern| pattern.child_by_field_name("alias"));
                is_understood = alias.is_none() || self.target_names(alias, &mut targets);
            }
            "as_pattern" if parent.kind() == "except_clause" => {
                is_understood = self.target_names(node.child_by_field_name("alias"), &mut targets);
            }
            "delete_statement" => {
                for item in named_children(node) {
                    is_understood &= self.target_names(Some(item), &mut targets);
                }
            }
            _ => {}
        }
        facts.is_unsafe |= !is_understood;
        facts.bound.extend(targets);
        true
    }

    fn record_import(
        &self,
        facts: &mut ScopeFacts<'t>,
        scope: Node<'t>,
        parent: Node<'t>,
        import: Node<'t>,
    ) {
        if child_of_kind(import, "wildcard_import").is_some() {
            facts.is_unsafe = true;
            return;
        }
        let names = import_bound_names(import, self.source);
        if import.kind() == "import_statement" && scope.kind() == "module" && parent == scope {
            for name in names {
                *facts.plain_imports.entry(name).or_default() += 1;
            }
        } else {
            self.bind(facts, scope, import, names);
        }
    }

    fn target_names(&self, target: Option<Node<'t>>, names: &mut Names<'t>) -> bool {
        let Some(target) = target else {
            return false;
        };
        let mut pending = vec![target];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "identifier" => {
                    names.insert(text(node, self.source));
                }
                "tuple_pattern"
                | "list_pattern"
                | "pattern_list"
                | "parenthesized_expression"
                | "as_pattern_target" => pending.extend(named_children(node)),
                "attribute" | "subscript" => {
                    let object = node.child_by_field_name("object");
                    pending.extend(object.or_else(|| node.named_child(0)));
                }
                _ => return false,
            }
        }
        true
    }
}

fn rebinds_dynamically(root: Node, source: &str) -> bool {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "global_statement" | "nonlocal_statement" => return true,
            "identifier" if NAMESPACE_MUTATORS.contains(&text(node, source)) => return true,
            _ => pending.extend(named_children(node)),
        }
    }
    false
}

#[derive(Debug)]
struct ModuleInstance<'t> {
    class: &'t str,
    proven: HashMap<&'t str, HashSet<usize>>,
}

/// Module-level names bound once to a constructor call, such as `client = Client()`.
pub struct ModuleInstances<'t> {
    by_name: HashMap<&'t str, ModuleInstance<'t>>,
    guard: ReceiverGuard<'t>,
}

impl<'t> ModuleInstances<'t> {
    pub fn new(root: Node<'t>, source: &'t str) -> Self {
        let mut declarations: HashMap<&str, Vec<(&str, Node)>> = HashMap::new();
        let mut assignments = Vec::new();
        for statement in named_children(root) {
            match statement.kind() {
                "class_definition" => {
                    if let Some(name) = field_text(statement, "name", source) {
                        let declared = declarations.entry(name).or_default();
                        declared.push((name, statement));
                    }
                }
                "import_from_statement" => {
                    for item in fields(statement, "name") {
                        let name = field_text(item, "name", source).unwrap_or(text(item, source));
                        let local = field_text(item, "alias", source).unwrap_or(name);
                        if is_identifier(name) && is_identifier(local) {
                            let declared = declarations.entry(local).or_default();
                            declared.push((name, statement));
                        }
                    }
                }
                "expression_statement" => assignments.extend(
                    named_children(statement)
                        .into_iter()
                        .filter(|child| child.kind() == "assignment"),
                ),
                _ => {}
            }
        }

        let mut by_name = HashMap::new();
        let mut guard = ReceiverGuard::new(root, source);
        for assignment in assignments {
            let Some((receiver, constructor)) = constructed(assignment, source) else {
                continue;
            };
            let origins = declarations.get(constructor).map(Vec::as_slice);
            let Some([(class, declaration)]) = origins else {
                continue;
            };
            if declaration.start_byte() >= assignment.start_byte() {
                continue;
            }
            let mut proven: HashMap<&str, HashSet<usize>> = HashMap::new();
            proven
                .entry(constructor)
                .or_default()
                .insert(declaration.id());
            proven.entry(receiver).or_default().insert(assignment.id());
            guard.proven = Some(proven.clone());
            if guard.is_proven(assignment, constructor) && guard.is_proven(assignment, receiver) {
                by_name.insert(receiver, ModuleInstance { class, proven });
            }
        }
        Self { by_name, guard }
    }

    pub fn class_of(&mut self, node: Node<'t>, name: &str) -> Option<&'t str> {
        let instance = self.by_name.get(name)?;
        let class = instance.class;
        self.guard.proven = Some(instance.proven.clone());
        self.guard.is_proven(node, name).then_some(class)
    }
}

fn constructed<'t>(assignment: Node<'t>, source: &'t str) -> Option<(&'t str, &'t str)> {
    let receiver = assignment.child_by_field_name("left")?;
    let call = assignment.child_by_field_name("right")?;
    let constructor = call
        .child_by_field_name("function")
        .filter(|_| call.kind() == "call")?;
    (receiver.kind() == "identifier" && constructor.kind() == "identifier")
        .then(|| (text(receiver, source), text(constructor, source)))
}
