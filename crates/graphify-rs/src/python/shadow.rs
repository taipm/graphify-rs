// Ported from graphify/extractors/python_scope.py:41-98, graphify/extractors/engine.py:4517-4561,
// graphify/extractors/engine.py:4761-4793 and graphify/extractors/engine.py:15660-15747

use std::collections::HashMap;

use tree_sitter::Node;

use crate::python::scope::{
    ComprehensionTargets, Names, assignment_targets, global_names, identifiers, import_bound_names,
    is_import, is_scope, local_import_names, local_names, parameter_names, rebound_names,
};
use crate::syntax::{ancestors, children, field_text, fields, named_children, text};

#[derive(Debug)]
struct ParameterScope<'t> {
    parameters: Names<'t>,
    rebound: Names<'t>,
}

/// Lexical lookups that decide whether a name at a node still means the module-level binding.
#[derive(Debug)]
pub struct Scopes<'t> {
    source: &'t str,
    root: Node<'t>,
    parameters: HashMap<usize, ParameterScope<'t>>,
    imports: HashMap<usize, Names<'t>>,
    globals: HashMap<usize, Names<'t>>,
    locals: HashMap<(usize, ComprehensionTargets), Names<'t>>,
    lambdas: HashMap<usize, Names<'t>>,
}

impl<'t> Scopes<'t> {
    pub fn new(root: Node<'t>, source: &'t str) -> Self {
        Self {
            source,
            root,
            parameters: HashMap::new(),
            imports: HashMap::new(),
            globals: HashMap::new(),
            locals: HashMap::new(),
            lambdas: HashMap::new(),
        }
    }

    pub fn local_imports(&mut self, scope: Node<'t>) -> &Names<'t> {
        self.imports
            .entry(scope.id())
            .or_insert_with(|| local_import_names(scope, self.source))
    }

    pub fn globals(&mut self, function: Node<'t>) -> &Names<'t> {
        self.globals
            .entry(function.id())
            .or_insert_with(|| global_names(function, self.source))
    }

    pub fn locals(
        &mut self,
        function: Node<'t>,
        comprehensions: ComprehensionTargets,
    ) -> &Names<'t> {
        self.locals
            .entry((function.id(), comprehensions))
            .or_insert_with(|| {
                if function == self.root {
                    rebound_names(function, self.source, comprehensions)
                } else {
                    local_names(function, self.source, comprehensions)
                }
            })
    }

    pub fn is_parameter(&mut self, node: Node<'t>, name: &str) -> bool {
        let mut child = node;
        let mut is_nearest = true;
        for scope in ancestors(node) {
            let is_function = scope.kind() == "function_definition";
            let is_definition = is_function || scope.kind() == "class_definition";
            let body = scope.child_by_field_name("body").filter(|_| is_definition);
            if let Some(body) = body.filter(|body| *body == child) {
                if is_function || is_nearest {
                    let source = self.source;
                    let facts =
                        self.parameters
                            .entry(scope.id())
                            .or_insert_with(|| ParameterScope {
                                parameters: parameter_names(scope, source),
                                rebound: declared_names(body, source),
                            });
                    if facts.rebound.contains(name) {
                        return false;
                    }
                    if is_function && facts.parameters.contains(name) {
                        return true;
                    }
                }
                is_nearest = false;
            }
            child = scope;
        }
        false
    }

    pub fn is_locally_imported(&mut self, node: Node<'t>, name: &str) -> bool {
        let mut child = node;
        let mut in_own_scope = true;
        for scope in ancestors(node) {
            let is_class = scope.kind() == "class_definition";
            if is_class && !in_own_scope {
                child = scope;
                continue;
            }
            if is_class || scope.kind() == "function_definition" {
                if scope.child_by_field_name("body") != Some(child) {
                    return false;
                }
                if self.local_imports(scope).contains(name) {
                    return true;
                }
                in_own_scope = false;
            }
            child = scope;
        }
        false
    }

    pub fn is_lambda_parameter(&mut self, node: Node<'t>, name: &str) -> bool {
        let mut child = node;
        for scope in ancestors(node) {
            match scope.kind() {
                "function_definition" | "class_definition" | "module" => return false,
                "lambda" if scope.child_by_field_name("body") == Some(child) => {
                    let source = self.source;
                    let parameters = self
                        .lambdas
                        .entry(scope.id())
                        .or_insert_with(|| parameter_names(scope, source));
                    if parameters.contains(name) {
                        return true;
                    }
                }
                _ => {}
            }
            child = scope;
        }
        false
    }

    pub fn is_bound_locally(&mut self, node: Node<'t>, name: &str) -> bool {
        let mut child = node;
        for scope in ancestors(node) {
            match scope.kind() {
                "list_comprehension"
                | "set_comprehension"
                | "dictionary_comprehension"
                | "generator_expression" => {
                    if comprehension_binds(scope, child, node, name, self.source) {
                        return true;
                    }
                }
                "function_definition" if scope.child_by_field_name("body") == Some(child) => {
                    if self.globals(scope).contains(name) {
                        return false;
                    }
                    let locals = self.locals(scope, ComprehensionTargets::Exclude);
                    if locals.contains(name) {
                        return true;
                    }
                }
                _ => {}
            }
            child = scope;
        }
        false
    }

    /// Whether a parameter, local or module-level rebinding hides the class a constructor names.
    pub fn hides_constructor(&mut self, node: Node<'t>, name: &str) -> bool {
        if matches!(name, "self" | "cls") {
            return false;
        }
        if self.is_lambda_parameter(node, name) {
            return true;
        }
        let mut comprehensions = ComprehensionTargets::Include;
        for scope in ancestors(node) {
            if scope.kind() == "function_definition" {
                if self.locals(scope, comprehensions).contains(name) {
                    return true;
                }
                comprehensions = ComprehensionTargets::Exclude;
            }
        }
        self.locals(self.root, comprehensions).contains(name)
    }

    pub fn constructor_origin(&mut self, node: Node<'t>, name: &str) -> ConstructorOrigin<'t> {
        let function = ancestors(node).find(|scope| {
            scope.kind() == "function_definition" && self.local_imports(*scope).contains(name)
        });
        let Some(body) = function.and_then(|function| function.child_by_field_name("body")) else {
            return ConstructorOrigin::File;
        };
        let mut origins = Vec::new();
        let mut pending = vec![body];
        while let Some(node) = pending.pop() {
            if is_scope(node) {
                continue;
            }
            if !is_import(node) {
                pending.extend(named_children(node));
                continue;
            }
            if import_bound_names(node, self.source).contains(&name) {
                let is_plain = fields(node, "name").into_iter().any(|item| {
                    let written = text(item, self.source);
                    written == name || written == format!("{name} as {name}")
                });
                origins.push(field_text(node, "module_name", self.source).filter(|_| is_plain));
            }
        }
        origins.dedup();
        match origins.as_slice() {
            [Some(module)] => ConstructorOrigin::Module(module),
            _ => ConstructorOrigin::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstructorOrigin<'t> {
    File,
    Module(&'t str),
    Unknown,
}

fn comprehension_binds<'t>(
    comprehension: Node<'t>,
    child: Node<'t>,
    node: Node<'t>,
    name: &str,
    source: &'t str,
) -> bool {
    let clauses: Vec<Node> = named_children(comprehension)
        .into_iter()
        .filter(|clause| clause.kind() == "for_in_clause")
        .collect();
    let in_first_iterable = clauses.first() == Some(&child)
        && child.child_by_field_name("right").is_some_and(|iterable| {
            (iterable.start_byte()..iterable.end_byte()).contains(&node.start_byte())
        });
    if in_first_iterable {
        return false;
    }
    let mut names = Names::new();
    for clause in clauses {
        assignment_targets(clause.child_by_field_name("left"), source, &mut names);
    }
    names.contains(name)
}

fn declared_names<'t>(body: Node<'t>, source: &'t str) -> Names<'t> {
    let mut names = Names::new();
    let mut pending = named_children(body);
    while let Some(node) = pending.pop() {
        match node.kind() {
            "function_definition" | "class_definition" => {
                names.extend(field_text(node, "name", source));
            }
            "global_statement" => names.extend(identifiers(node, source)),
            "import_statement" | "import_from_statement" => {
                names.extend(import_bound_names(node, source));
            }
            "lambda" => {}
            _ => pending.extend(children(node)),
        }
    }
    names
}
