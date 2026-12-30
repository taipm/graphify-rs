// Ported from graphify/extractors/engine.py:3615-3806, graphify/extractors/engine.py:7074-7121
// and graphify/extractors/engine.py:13757-13814

use tree_sitter::Node;

use crate::swift::Extractor;
use crate::syntax::{children, text};

pub fn record_property(extractor: &mut Extractor<'_>, node: Node<'_>) {
    let mut prop_type = property_type(node, extractor.source).or_else(|| {
        children(node)
            .into_iter()
            .find(|child| child.kind() == "type_annotation")
            .and_then(|annotation| first_type_ref(annotation, extractor.source))
    });
    let mut factory = None;
    if prop_type.is_none() {
        for child in children(node) {
            if child.kind() == "call_expression" {
                prop_type = constructor_type(child, extractor.source);
                if prop_type.is_none() {
                    factory = factory_call(child, extractor.source);
                }
            } else if child.kind() == "navigation_expression" {
                prop_type = static_head(child, extractor.source);
            }
        }
    }
    if prop_type.is_none() {
        prop_type = environment_type(node, extractor.source);
    }
    let Some(name) = property_name(node, extractor.source) else {
        return;
    };
    if let Some(prop_type) = prop_type {
        extractor.swift_types.insert(name, prop_type);
    } else if let Some(factory) = factory {
        extractor.swift_factories.entry(name).or_insert(factory);
    }
}

pub fn record_parameters(extractor: &mut Extractor<'_>, node: Node<'_>) {
    for child in children(node) {
        if child.kind() != "parameter" {
            continue;
        }
        let Some(type_node) = child.child_by_field_name("type") else {
            continue;
        };
        let Some(param_type) = receiver_type(type_node, extractor.source)
            .or_else(|| first_type_ref(type_node, extractor.source))
        else {
            continue;
        };
        let Some(name) = child
            .child_by_field_name("name")
            .map(|name| text(name, extractor.source).to_owned())
        else {
            continue;
        };
        extractor.swift_types.insert(name, param_type);
    }
}

pub fn record_locals(extractor: &mut Extractor<'_>, body: Node<'_>) {
    let mut stack = vec![body];
    while let Some(node) = stack.pop() {
        if node.kind() == "function_declaration" && node.id() != body.id() {
            continue;
        }
        if node.kind() == "property_declaration" {
            record_local(extractor, node);
        }
        stack.extend(children(node));
    }
}

fn record_local(extractor: &mut Extractor<'_>, node: Node<'_>) {
    let mut prop_type = None;
    let mut factory = None;
    for child in children(node) {
        if child.kind() == "call_expression" {
            prop_type = constructor_type(child, extractor.source);
            if prop_type.is_none() {
                factory = factory_call(child, extractor.source);
            }
            break;
        }
        if child.kind() == "navigation_expression" {
            prop_type = static_head(child, extractor.source);
            break;
        }
    }
    let Some(name) = property_name(node, extractor.source) else {
        return;
    };
    if let Some(prop_type) = prop_type {
        extractor.swift_types.entry(name).or_insert(prop_type);
    } else if let Some(factory) = factory
        && !extractor.swift_types.contains_key(&name)
    {
        extractor.swift_factories.entry(name).or_insert(factory);
    }
}

fn first_type_ref(node: Node<'_>, source: &str) -> Option<String> {
    crate::swift::calls::field_refs_from(node, source)
        .into_iter()
        .find(|(_, generic)| !generic)
        .map(|(name, _)| name.to_owned())
}

fn property_type(node: Node<'_>, source: &str) -> Option<String> {
    children(node)
        .into_iter()
        .find(|child| child.kind() == "type_annotation")
        .and_then(|annotation| receiver_type(annotation, source))
}

fn receiver_type(node: Node<'_>, source: &str) -> Option<String> {
    match node.kind() {
        "user_type" => {
            let names: Vec<&str> = children(node)
                .into_iter()
                .filter(|child| child.kind() == "type_identifier")
                .map(|child| text(child, source))
                .collect();
            (!names.is_empty()).then(|| names.join("."))
        }
        "type_annotation" | "optional_type" | "implicitly_unwrapped_optional_type" => {
            children(node)
                .into_iter()
                .find_map(|child| receiver_type(child, source))
        }
        _ => None,
    }
}

fn constructor_type(node: Node<'_>, source: &str) -> Option<String> {
    let first = children(node).into_iter().next()?;
    if first.kind() == "simple_identifier" {
        let name = text(first, source);
        return name
            .chars()
            .next()
            .is_some_and(char::is_uppercase)
            .then(|| name.to_owned());
    }
    None
}

fn factory_call(node: Node<'_>, source: &str) -> Option<(String, String)> {
    let first = children(node).into_iter().next()?;
    if first.kind() != "navigation_expression" {
        return None;
    }
    let named: Vec<Node<'_>> = children(first)
        .into_iter()
        .filter(|child| child.is_named())
        .collect();
    let [head, suffix] = named.as_slice() else {
        return None;
    };
    if head.kind() != "simple_identifier" || suffix.kind() != "navigation_suffix" {
        return None;
    }
    let factory = text(*head, source);
    if !factory.chars().next().is_some_and(char::is_uppercase) {
        return None;
    }
    let method = children(*suffix)
        .into_iter()
        .find(|child| child.kind() == "simple_identifier")
        .map(|child| text(child, source))?;
    Some((factory.to_owned(), method.to_owned()))
}

fn static_head(node: Node<'_>, source: &str) -> Option<String> {
    let head = children(node).into_iter().next()?;
    if head.kind() != "simple_identifier" {
        return None;
    }
    let name = text(head, source);
    name.chars()
        .next()
        .is_some_and(char::is_uppercase)
        .then(|| name.to_owned())
}

fn environment_type(node: Node<'_>, source: &str) -> Option<String> {
    for child in children(node) {
        if child.kind() != "modifiers" {
            continue;
        }
        for attribute in children(child) {
            if attribute.kind() != "attribute" {
                continue;
            }
            let head = children(attribute)
                .into_iter()
                .find(|part| part.kind() == "user_type")
                .map(|part| text(part, source));
            if head != Some("Environment") {
                continue;
            }
            let Some(argument) = children(attribute)
                .into_iter()
                .find(|part| part.kind() == "navigation_expression")
            else {
                continue;
            };
            let named: Vec<Node<'_>> = children(argument)
                .into_iter()
                .filter(|part| part.is_named())
                .collect();
            let [ident, suffix] = named.as_slice() else {
                continue;
            };
            if ident.kind() != "simple_identifier" || suffix.kind() != "navigation_suffix" {
                continue;
            }
            if text(*suffix, source) != ".self" {
                continue;
            }
            let name = text(*ident, source);
            if name.chars().next().is_some_and(char::is_uppercase) {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn property_name(node: Node<'_>, source: &str) -> Option<String> {
    for child in children(node) {
        if child.kind() == "pattern"
            && let Some(name) = children(child)
                .into_iter()
                .find(|part| part.kind() == "simple_identifier")
        {
            return Some(text(name, source).to_owned());
        }
        if child.kind() == "simple_identifier" {
            return Some(text(child, source).to_owned());
        }
    }
    None
}
