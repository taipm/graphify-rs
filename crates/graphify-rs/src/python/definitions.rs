// Ported from graphify/extractors/engine.py:4280-4418, graphify/extractors/engine.py:5217-5247
// and graphify/extractors/engine.py:18450-18469

use tree_sitter::Node;

use crate::python::facts::Fixture;
use crate::python::names::ITERATOR_WRAPPERS;
use crate::python::scope::{Names, assignment_targets, identifiers, is_scope};
use crate::python::typing::{LocalTypes, class_ref, last_part};
use crate::syntax::{
    child_of_kind, children, field_text, named_children, starts_uppercase, text, walk_below,
};

const FIXTURE_DECORATORS: [&str; 3] = ["pytest.fixture", "fixture", "pytest_asyncio.fixture"];
const PROPERTY_DECORATORS: [&str; 3] = ["property", "cached_property", "functools.cached_property"];

pub fn undecorated(node: Node) -> Node {
    node.child_by_field_name("definition")
        .filter(|_| node.kind() == "decorated_definition")
        .unwrap_or(node)
}

fn decorators<'t>(definition: Node<'t>) -> Vec<Node<'t>> {
    definition
        .parent()
        .filter(|parent| parent.kind() == "decorated_definition")
        .map(children)
        .unwrap_or_default()
        .into_iter()
        .filter(|child| child.kind() == "decorator")
        .filter_map(|decorator| decorator.named_child(0))
        .collect()
}

pub fn is_property(function: Node, source: &str) -> bool {
    decorators(function).into_iter().any(|decorator| {
        let written = text(decorator, source);
        PROPERTY_DECORATORS.contains(&written) || written.ends_with(".getter")
    })
}

pub fn is_overload(function: Node, source: &str) -> bool {
    decorators(function).into_iter().any(|decorator| {
        let written = text(decorator, source);
        written == "overload" || written.ends_with(".overload")
    })
}

pub fn is_fixture(function: Node, source: &str) -> bool {
    decorators(function).into_iter().any(|decorator| {
        let callee = decorator
            .child_by_field_name("function")
            .filter(|_| decorator.kind() == "call");
        FIXTURE_DECORATORS.contains(&text(callee.unwrap_or(decorator), source))
    })
}

pub fn decorator_name<'t>(decorator: Node<'t>, source: &'t str) -> Option<&'t str> {
    let expression = decorator.named_child(0)?;
    let target = expression
        .child_by_field_name("function")
        .filter(|_| expression.kind() == "call")
        .unwrap_or(expression);
    match target.kind() {
        "attribute" => field_text(target, "attribute", source),
        "identifier" => Some(text(target, source)),
        _ => None,
    }
}

pub fn is_test_module(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let is_python = name.strip_suffix(".py");
    name == "conftest.py"
        || is_python.is_some_and(|stem| stem.starts_with("test_") || stem.ends_with("_test"))
}

pub fn fixture_type(function: Node, source: &str, locals: &LocalTypes) -> Fixture {
    let class = match function.child_by_field_name("return_type") {
        Some(annotation) => yielded_class(annotation, source),
        None => returned_class(function, source, locals),
    };
    class.map_or(Fixture::Untyped, |class| Fixture::Typed(class.to_owned()))
}

fn yielded_class<'t>(annotation: Node<'t>, source: &'t str) -> Option<&'t str> {
    let mut node = annotation;
    loop {
        node = match node.kind() {
            "type" => node.named_child(0)?,
            "generic_type" => {
                let parts = named_children(node);
                let head = parts
                    .iter()
                    .find(|part| matches!(part.kind(), "identifier" | "attribute"))?;
                if !ITERATOR_WRAPPERS.contains(&last_part(text(*head, source))) {
                    return None;
                }
                child_of_kind(node, "type_parameter")?.named_child(0)?
            }
            "identifier" | "attribute" => {
                return Some(last_part(text(node, source))).filter(|name| starts_uppercase(name));
            }
            _ => return None,
        };
    }
}

fn returned_class<'t>(
    function: Node<'t>,
    source: &'t str,
    locals: &LocalTypes<'t>,
) -> Option<&'t str> {
    let mut found = Vec::new();
    walk_below(function.child_by_field_name("body")?, |node| {
        if !matches!(node.kind(), "return_statement" | "yield") {
            return !is_scope(node);
        }
        if let Some(value) = node.named_child(0) {
            found.push(match value.kind() {
                "call" => value
                    .child_by_field_name("function")
                    .filter(|callee| matches!(callee.kind(), "identifier" | "attribute"))
                    .and_then(|callee| class_ref(callee, source)),
                "identifier" => locals
                    .get(text(value, source))
                    .and_then(|local_type| local_type.class()),
                _ => None,
            });
        }
        false
    });
    let first = *found.first()?;
    first.filter(|_| found.iter().all(|class| *class == first))
}

/// Parameters pytest may fill: no annotation, no default and never rebound.
pub fn fixture_parameters<'t>(function: Node<'t>, source: &'t str) -> Names<'t> {
    let parameters = function.child_by_field_name("parameters").map(children);
    let mut names: Names = parameters
        .unwrap_or_default()
        .into_iter()
        .filter(|parameter| parameter.kind() == "identifier")
        .map(|parameter| text(parameter, source))
        .filter(|name| !matches!(*name, "self" | "cls"))
        .collect();
    if let Some(body) = function.child_by_field_name("body") {
        let mut rebound = Names::new();
        walk_below(body, |node| {
            match node.kind() {
                "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
                    assignment_targets(node.child_by_field_name("left"), source, &mut rebound);
                }
                "named_expression" => {
                    assignment_targets(node.child_by_field_name("name"), source, &mut rebound);
                }
                "as_pattern_target"
                | "global_statement"
                | "nonlocal_statement"
                | "delete_statement" => rebound.extend(identifiers(node, source)),
                _ => {}
            }
            !is_scope(node)
        });
        names.retain(|name| !rebound.contains(name));
    }
    names
}
