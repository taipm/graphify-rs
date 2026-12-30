// Ported from graphify/extractors/engine.py:131-300

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::python::definitions::undecorated;
use crate::python::names::{ANNOTATION_NOISE, TYPE_CONTAINERS};
use crate::syntax::{child_of_kind, children, field_text, fields, named_children, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Type,
    GenericArgument,
}

/// A type as written: `qualifier` is `mod` in `mod.Name`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeName<'t> {
    pub name: &'t str,
    pub qualifier: Option<&'t str>,
}

impl<'t> TypeName<'t> {
    fn parse(written: &'t str) -> Self {
        match written.rsplit_once('.') {
            Some((qualifier, name)) => Self {
                name,
                qualifier: Some(qualifier),
            },
            None => Self {
                name: written,
                qualifier: None,
            },
        }
    }

    fn is_noise(self) -> bool {
        self.name.is_empty()
            || TYPE_CONTAINERS.contains(&self.name)
            || ANNOTATION_NOISE.contains(&self.name)
    }
}

pub fn collect_type_refs<'t>(
    annotation: Node<'t>,
    source: &'t str,
    type_parameters: &HashSet<&str>,
) -> Vec<(TypeName<'t>, Role)> {
    let mut refs = Vec::new();
    let mut stack = vec![(annotation, Role::Type)];
    while let Some((node, role)) = stack.pop() {
        let nested: Vec<(Node, Role)> = match node.kind() {
            "identifier" | "attribute" => {
                let written = TypeName::parse(text(node, source));
                let is_parameter =
                    node.kind() == "identifier" && type_parameters.contains(written.name);
                if !written.is_noise() && !is_parameter {
                    refs.push((written, role));
                }
                continue;
            }
            "generic_type" => children(node)
                .into_iter()
                .flat_map(|child| match child.kind() {
                    "identifier" => vec![(child, role)],
                    "type_parameter" => named_children(child)
                        .into_iter()
                        .map(|argument| (argument, Role::GenericArgument))
                        .collect(),
                    _ => Vec::new(),
                })
                .collect(),
            "subscript" => {
                let value = node.child_by_field_name("value");
                let arguments = named_children(node)
                    .into_iter()
                    .filter(|child| Some(*child) != value)
                    .map(|argument| (argument, Role::GenericArgument));
                value
                    .into_iter()
                    .map(|value| (value, role))
                    .chain(arguments)
                    .collect()
            }
            _ => named_children(node)
                .into_iter()
                .map(|child| (child, role))
                .collect(),
        };
        stack.extend(nested.into_iter().rev());
    }
    refs
}

pub fn type_parameters_in_scope<'t>(node: Node<'t>, source: &'t str) -> HashSet<&'t str> {
    let scopes = std::iter::successors(Some(node), Node::parent);
    scopes
        .filter(|scope| matches!(scope.kind(), "function_definition" | "class_definition"))
        .filter_map(|scope| {
            scope
                .child_by_field_name("type_parameters")
                .or_else(|| child_of_kind(scope, "type_parameter"))
        })
        .flat_map(named_children)
        .filter_map(declared_parameter)
        .map(|name| text(name, source))
        .collect()
}

fn declared_parameter(parameter: Node<'_>) -> Option<Node<'_>> {
    let node = unwrap_type(parameter)?;
    match node.kind() {
        "identifier" => Some(node),
        "constrained_type" | "default_type" => {
            unwrap_type(node.named_child(0)?).filter(|name| name.kind() == "identifier")
        }
        "splat_type" | "dictionary_splat_type" => child_of_kind(node, "identifier"),
        _ => None,
    }
}

fn unwrap_type(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "type" {
        node.named_child(0)
    } else {
        Some(node)
    }
}

/// How module-level imports and re-assignments spell the names annotations use.
#[derive(Debug, Default)]
pub struct AnnotationNames<'t> {
    modules: HashMap<&'t str, String>,
    replacements: HashMap<&'t str, TypeName<'t>>,
}

impl<'t> AnnotationNames<'t> {
    pub fn new(root: Node<'t>, source: &'t str) -> Self {
        let mut names = Self::default();
        for statement in named_children(root) {
            let statement = undecorated(statement);
            match statement.kind() {
                "class_definition" | "function_definition" => {
                    if let Some(name) = field_text(statement, "name", source) {
                        names.modules.remove(name);
                        names.replacements.remove(name);
                    }
                }
                "import_statement" | "import_from_statement" => names.import(statement, source),
                "expression_statement" => names.reassign(statement, source),
                _ => {}
            }
        }
        names
    }

    fn import(&mut self, statement: Node<'t>, source: &'t str) {
        let module = statement.child_by_field_name("module_name");
        if module.is_some_and(|module| module.kind() == "relative_import") {
            return;
        }
        for item in fields(statement, "name") {
            let name = field_text(item, "name", source).unwrap_or(text(item, source));
            let alias = field_text(item, "alias", source);
            let first = name.split('.').next().unwrap_or(name);
            let (local, spelled) = match (module, alias) {
                (Some(module), alias) => (
                    alias.unwrap_or(name),
                    format!("{}.{name}", text(module, source)),
                ),
                (None, Some(alias)) => (alias, name.to_owned()),
                (None, None) => (first, first.to_owned()),
            };
            self.modules.insert(local, spelled);
            self.replacements.remove(local);
        }
    }

    fn reassign(&mut self, statement: Node<'t>, source: &'t str) {
        let assignment = statement
            .named_child(0)
            .filter(|child| child.kind() == "assignment");
        let target = |field| assignment?.child_by_field_name(field);
        let (Some(left), Some(right)) = (target("left"), target("right")) else {
            return;
        };
        if left.kind() != "identifier" {
            return;
        }
        let name = text(left, source);
        self.replacements.remove(name);
        if self.modules.contains_key(name) && matches!(right.kind(), "identifier" | "attribute") {
            let written = TypeName::parse(text(right, source));
            self.replacements.insert(name, written);
        }
    }

    pub fn resolve(&self, written: TypeName<'t>) -> TypeName<'t> {
        match written.qualifier {
            Some(_) => written,
            None => self
                .replacements
                .get(written.name)
                .copied()
                .unwrap_or(written),
        }
    }

    /// The absolute module a qualified type is written under, when an import supplies it.
    pub fn module_of(&self, qualifier: &str) -> Option<String> {
        let (head, rest) = match qualifier.split_once('.') {
            Some((head, rest)) => (head, Some(rest)),
            None => (qualifier, None),
        };
        let module = self.modules.get(head)?;
        Some(match rest {
            Some(rest) => format!("{module}.{rest}"),
            None => module.clone(),
        })
    }
}
