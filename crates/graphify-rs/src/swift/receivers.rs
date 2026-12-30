// Ported from graphify/extractors/engine.py:3753-3863 and graphify/extractors/engine.py:7074-7121

use std::collections::HashMap;

use tree_sitter::Node;

use crate::swift::names::property_name;
use crate::syntax::{children, text};

pub fn constructor_type(call: Node, source: &str) -> Option<String> {
    let first = children(call).into_iter().next()?;
    if first.kind() == "simple_identifier" {
        let name = text(first, source);
        if name.chars().next().is_some_and(char::is_uppercase) {
            return Some(name.to_owned());
        }
    }
    if first.kind() == "navigation_expression" {
        let name = receiver_name(first, source)?;
        if name.contains('.') {
            return Some(name);
        }
    }
    None
}

pub fn factory_call(call: Node, source: &str) -> Option<(String, String)> {
    let first = children(call).into_iter().next()?;
    if first.kind() != "navigation_expression" {
        return None;
    }
    let named: Vec<Node> = children(first).into_iter().filter(Node::is_named).collect();
    let [head, suffix] = named.as_slice() else {
        return None;
    };
    if head.kind() != "simple_identifier" || suffix.kind() != "navigation_suffix" {
        return None;
    }
    let factory = text(*head, source);
    if factory.is_empty() || !factory.chars().next().is_some_and(char::is_uppercase) {
        return None;
    }
    let method = children(*suffix)
        .into_iter()
        .find(|child| child.kind() == "simple_identifier")
        .map(|child| text(child, source))?;
    Some((factory.to_owned(), method.to_owned()))
}

pub fn receiver_name(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "simple_identifier" => Some(text(node, source).to_owned()),
        "navigation_expression" => {
            let mut names = Vec::new();
            let mut stack = vec![node];
            let mut complete = true;
            while let Some(child) = stack.pop() {
                match child.kind() {
                    "simple_identifier" => names.push(text(child, source).to_owned()),
                    "navigation_expression" | "navigation_suffix" => {
                        let mut named: Vec<Node> =
                            children(child).into_iter().filter(Node::is_named).collect();
                        named.reverse();
                        stack.extend(named);
                    }
                    _ => {
                        complete = false;
                        break;
                    }
                }
            }
            if complete
                && !names.is_empty()
                && names
                    .iter()
                    .all(|name| name.chars().next().is_some_and(char::is_uppercase))
            {
                names.reverse();
                return Some(names.join("."));
            }
            let head = children(node).into_iter().next()?;
            if head.kind() == "simple_identifier" {
                return Some(text(head, source).to_owned());
            }
            if head.kind() == "self_expression" {
                return children(node).into_iter().find_map(|child| {
                    (child.kind() == "navigation_suffix").then(|| {
                        children(child)
                            .into_iter()
                            .find(|sub| sub.kind() == "simple_identifier")
                            .map(|sub| text(sub, source).to_owned())
                    })?
                });
            }
            None
        }
        _ => None,
    }
}

pub fn operand_tail(mut node: Node) -> Node {
    loop {
        match node.kind() {
            "additive_expression" | "multiplicative_expression" => {
                let Some(rhs) = node.child_by_field_name("rhs") else {
                    return node;
                };
                node = rhs;
            }
            "prefix_expression"
                if children(node)
                    .first()
                    .is_none_or(|child| child.kind() != ".") =>
            {
                let Some(target) = node.child_by_field_name("target") else {
                    return node;
                };
                node = target;
            }
            _ => return node,
        }
    }
}

pub fn attribute_type_name(node: Node, source: &str) -> Option<String> {
    for child in children(node) {
        if child.kind() != "modifiers" {
            continue;
        }
        for attr in children(child) {
            if attr.kind() != "attribute" {
                continue;
            }
            let Some(head) = children(attr)
                .into_iter()
                .find(|part| part.kind() == "user_type")
            else {
                continue;
            };
            if text(head, source) != "Environment" {
                continue;
            }
            let Some(arg) = children(attr)
                .into_iter()
                .find(|part| part.kind() == "navigation_expression")
            else {
                continue;
            };
            let named: Vec<Node> = children(arg).into_iter().filter(Node::is_named).collect();
            let [ident, suffix] = named.as_slice() else {
                continue;
            };
            if ident.kind() != "simple_identifier"
                || suffix.kind() != "navigation_suffix"
                || text(*suffix, source) != ".self"
            {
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

pub fn local_var_types(
    body: Node,
    source: &str,
    table: &mut HashMap<String, String>,
    factory: &mut HashMap<String, (String, String)>,
) {
    let mut stack = vec![body];
    while let Some(node) = stack.pop() {
        if node.kind() == "function_declaration" && node != body {
            continue;
        }
        if node.kind() == "property_declaration" {
            let mut prop_type = None;
            let mut factory_bind = None;
            for child in children(node) {
                if child.kind() == "call_expression" {
                    prop_type = constructor_type(child, source);
                    if prop_type.is_none() {
                        factory_bind = factory_call(child, source);
                    }
                    break;
                }
                if child.kind() == "navigation_expression" {
                    if let Some(head) = children(child).into_iter().next()
                        && head.kind() == "simple_identifier"
                        && text(head, source)
                            .chars()
                            .next()
                            .is_some_and(char::is_uppercase)
                    {
                        prop_type = Some(text(head, source).to_owned());
                    }
                    break;
                }
            }
            if let Some(name) = property_name(node, source) {
                if let Some(prop_type) = prop_type {
                    table.entry(name.to_owned()).or_insert(prop_type);
                } else if let Some(bind) = factory_bind
                    && !table.contains_key(name)
                    && !factory.contains_key(name)
                {
                    factory.insert(name.to_owned(), bind);
                }
            }
        }
        stack.extend(children(node));
    }
}
