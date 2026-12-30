// Ported from graphify/extractors/engine.py:5352-5396 and graphify/extractors/engine.py:10437-10613

use std::collections::HashMap;

use tree_sitter::Node;

use crate::python::facts::Span;
use crate::python::scope::{Names, assignment_targets, identifiers, parameter_name};
use crate::syntax::{
    child_of_kind, children, fields, is_identifier, named_children, starts_uppercase, text,
    walk_below,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalType<'t> {
    Class(&'t str),
    CallResult(Span),
    Unknown,
}

impl<'t> LocalType<'t> {
    fn of_class(class: Option<&'t str>) -> Self {
        class.map_or(Self::Unknown, Self::Class)
    }

    pub fn class(self) -> Option<&'t str> {
        match self {
            Self::Class(class) => Some(class),
            Self::CallResult(_) | Self::Unknown => None,
        }
    }
}

pub type LocalTypes<'t> = HashMap<&'t str, LocalType<'t>>;

pub fn last_part(dotted: &str) -> &str {
    dotted.rsplit('.').next().unwrap_or(dotted)
}

/// The one class an annotation or constructor callee names.
pub fn class_ref<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    let mut node = node;
    loop {
        node = match node.kind() {
            "type" => sole(named_children(node))?,
            "identifier" => return Some(text(node, source)).filter(|name| starts_uppercase(name)),
            "attribute" => node.child_by_field_name("attribute")?,
            "string" => {
                let name = last_part(text(node, source).trim_matches(['"', '\''])).trim();
                return Some(name).filter(|name| is_identifier(name) && starts_uppercase(name));
            }
            "subscript" => {
                let value = node.child_by_field_name("value")?;
                let argument = sole(fields(node, "subscript"))?;
                Some(argument).filter(|_| last_part(text(value, source)) == "Optional")?
            }
            "generic_type" => match named_children(node).as_slice() {
                [head, arguments]
                    if head.kind() == "identifier"
                        && text(*head, source) == "Optional"
                        && arguments.kind() == "type_parameter" =>
                {
                    sole(named_children(*arguments))?
                }
                _ => return None,
            },
            "binary_operator" => {
                let left = node.child_by_field_name("left")?;
                let right = node.child_by_field_name("right")?;
                if right.kind() == "none" {
                    left
                } else if left.kind() == "none" {
                    right
                } else {
                    return None;
                }
            }
            _ => return None,
        };
    }
}

fn sole(nodes: Vec<Node>) -> Option<Node> {
    match nodes.as_slice() {
        [node] => Some(*node),
        _ => None,
    }
}

fn bind<'t>(types: &mut LocalTypes<'t>, name: &'t str, local_type: LocalType<'t>) {
    types
        .entry(name)
        .and_modify(|known| {
            if *known != local_type {
                *known = LocalType::Unknown;
            }
        })
        .or_insert(local_type);
}

fn forget<'t>(types: &mut LocalTypes<'t>, names: Names<'t>) {
    types.extend(names.into_iter().map(|name| (name, LocalType::Unknown)));
}

/// Types the parameters and locals of one function that are only ever bound to one class.
pub fn local_types<'t>(function: Node<'t>, source: &'t str) -> LocalTypes<'t> {
    let mut types = LocalTypes::new();
    let parameters = function.child_by_field_name("parameters").map(children);
    for parameter in parameters.unwrap_or_default() {
        if let Some(name) = parameter_name(parameter) {
            let annotation = parameter.child_by_field_name("type");
            let class = annotation.and_then(|annotation| class_ref(annotation, source));
            types.insert(text(name, source), LocalType::of_class(class));
        }
    }
    let Some(body) = function.child_by_field_name("body") else {
        return types;
    };
    let mut pending = vec![(body, false)];
    while let Some((parent, in_nested_scope)) = pending.pop() {
        for node in children(parent) {
            match node.kind() {
                "function_definition" => {
                    walk_below(node, |nested| {
                        if nested.kind() == "nonlocal_statement" {
                            forget(&mut types, identifiers(nested, source));
                        }
                        true
                    });
                    continue;
                }
                "lambda" => {
                    if let Some(parameters) = node.child_by_field_name("parameters") {
                        forget(&mut types, identifiers(parameters, source));
                    }
                }
                "case_pattern" | "import_statement" | "import_from_statement" => {
                    forget(&mut types, identifiers(node, source));
                    continue;
                }
                _ => {
                    if let Some((name, local_type)) = typed_binding(node, source) {
                        let known = if in_nested_scope {
                            LocalType::Unknown
                        } else {
                            local_type
                        };
                        bind(&mut types, name, known);
                    } else {
                        forget(&mut types, untyped_names(node, source));
                    }
                }
            }
            let is_nested = matches!(node.kind(), "lambda" | "class_definition");
            pending.push((node, in_nested_scope || is_nested));
        }
    }
    types
}

fn typed_binding<'t>(node: Node<'t>, source: &'t str) -> Option<(&'t str, LocalType<'t>)> {
    match node.kind() {
        "assignment" => {
            let left = node
                .child_by_field_name("left")
                .filter(|left| left.kind() == "identifier")?;
            let right = node.child_by_field_name("right");
            let local_type = if let Some(annotation) = node.child_by_field_name("type") {
                LocalType::of_class(class_ref(annotation, source))
            } else if let Some(call) = right.filter(|right| right.kind() == "call") {
                let function = call.child_by_field_name("function")?;
                match class_ref(function, source) {
                    Some(class) => LocalType::Class(class),
                    None if function.kind() == "attribute" => {
                        LocalType::CallResult((call.start_byte(), call.end_byte()))
                    }
                    None => LocalType::Unknown,
                }
            } else {
                LocalType::Unknown
            };
            Some((text(left, source), local_type))
        }
        "as_pattern" => {
            let alias = node.child_by_field_name("alias")?;
            let name = child_of_kind(alias, "identifier")?;
            let class = node
                .parent()
                .filter(|parent| parent.kind() == "with_item")
                .and_then(|_| node.named_child(0))
                .filter(|value| value.kind() == "call")
                .and_then(|call| call.child_by_field_name("function"))
                .and_then(|function| class_ref(function, source));
            Some((text(name, source), LocalType::of_class(class)))
        }
        _ => None,
    }
}

fn untyped_names<'t>(node: Node<'t>, source: &'t str) -> Names<'t> {
    let mut names = Names::new();
    match node.kind() {
        "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
            assignment_targets(node.child_by_field_name("left"), source, &mut names);
        }
        "named_expression" => {
            assignment_targets(node.child_by_field_name("name"), source, &mut names);
        }
        "as_pattern" => {
            if let Some(alias) = node.child_by_field_name("alias") {
                names = identifiers(alias, source);
            }
        }
        "global_statement" | "nonlocal_statement" => names = identifiers(node, source),
        _ => {}
    }
    names
}

/// `X` when `node` is `self.X`.
pub fn self_attribute<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    let object = node
        .child_by_field_name("object")
        .filter(|_| node.kind() == "attribute")?;
    let attribute = node.child_by_field_name("attribute")?;
    (text(object, source) == "self").then(|| text(attribute, source))
}

/// Every `self.X = ...` in a method body, with the class the value is known to have.
pub fn self_attribute_types<'t>(
    body: Node<'t>,
    source: &'t str,
    locals: &LocalTypes<'t>,
) -> Vec<(&'t str, Option<&'t str>)> {
    let mut found = Vec::new();
    walk_below(body, |node| {
        if crate::python::scope::is_scope(node) {
            return false;
        }
        let right = node.child_by_field_name("right");
        let target = node
            .child_by_field_name("left")
            .filter(|_| node.kind() == "assignment");
        let (Some(left), false) = (target, right.is_some_and(|value| value.kind() == "none"))
        else {
            return true;
        };
        let written = match (node.child_by_field_name("type"), right) {
            (Some(annotation), _) => Some(text(annotation, source)),
            (None, Some(value)) if value.kind() == "call" => value
                .child_by_field_name("function")
                .map(|function| text(function, source)),
            (None, Some(value)) if value.kind() == "identifier" => locals
                .get(text(value, source))
                .and_then(|local_type| local_type.class()),
            _ => None,
        };
        let class = written.filter(|name| is_identifier(name) && starts_uppercase(name));
        if left.kind() == "pattern_list" {
            let targets = named_children(left).into_iter();
            found.extend(
                targets
                    .filter_map(|target| self_attribute(target, source))
                    .map(|attribute| (attribute, None)),
            );
        } else if let Some(attribute) = self_attribute(left, source) {
            found.push((attribute, class));
        }
        true
    });
    found
}
