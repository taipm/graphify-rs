// Ported from graphify/extractors/engine.py:2216-2222 and graphify/extractors/engine.py:2516-2526

use tree_sitter::Node;

use crate::syntax::{named_children, text};

pub(super) fn function_property(member: Node, _source: &str) -> bool {
    unwrap_type(member.child_by_field_name("type")).is_some_and(|ty| ty.kind() == "function_type")
}

pub(super) fn indexed_callable(member: Node, source: &str) -> bool {
    let Some(ty) = unwrap_type(member.child_by_field_name("type")) else {
        return false;
    };
    if ty.kind() != "lookup_type" {
        return false;
    }
    let Some(object) = ty.child_by_field_name("object").or_else(|| {
        named_children(ty).into_iter().find(|child| {
            matches!(
                child.kind(),
                "type_identifier" | "identifier" | "nested_type_identifier"
            )
        })
    }) else {
        return false;
    };
    let Some(index) = ty.child_by_field_name("index").or_else(|| {
        named_children(ty).into_iter().find(|child| {
            matches!(
                child.kind(),
                "literal_type" | "string" | "template_literal_type"
            )
        })
    }) else {
        return false;
    };
    let owner = text(object, source).rsplit('.').next().unwrap_or("");
    let key = literal_key(index, source);
    if owner.is_empty() || key.is_empty() {
        return false;
    }
    member_is_callable(root(member), source, owner, &key, 0)
}

fn member_is_callable(root: Node, source: &str, owner: &str, key: &str, depth: u8) -> bool {
    if depth > 8 {
        return false;
    }
    let mut found = false;
    crate::syntax::walk_below(root, |node| {
        if found {
            return false;
        }
        if !matches!(
            node.kind(),
            "type_alias_declaration" | "interface_declaration"
        ) {
            return true;
        }
        let Some(name) = node.child_by_field_name("name") else {
            return true;
        };
        if text(name, source) != owner {
            return true;
        }
        if let Some(hit) = callable_member(node, source, key) {
            found = hit;
            return false;
        }
        for base in heritage_names(node, source) {
            if member_is_callable(root, source, &base, key, depth + 1) {
                found = true;
                return false;
            }
        }
        false
    });
    found
}

fn callable_member(decl: Node, source: &str, key: &str) -> Option<bool> {
    let body = decl
        .child_by_field_name("value")
        .or_else(|| decl.child_by_field_name("body"))
        .and_then(object_body)?;
    for member in named_children(body) {
        let Some(name_node) = member.child_by_field_name("name") else {
            continue;
        };
        if text(name_node, source) != key {
            continue;
        }
        return Some(member.kind() == "method_signature" || function_property(member, source));
    }
    None
}

fn heritage_names(decl: Node, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    for child in children_of(decl) {
        if child.kind() != "extends_type_clause" && child.kind() != "extends_clause" {
            continue;
        }
        for base in named_children(child) {
            let raw = text(base, source);
            let name = raw
                .split('<')
                .next()
                .unwrap_or(raw)
                .rsplit('.')
                .next()
                .unwrap_or(raw);
            if !name.is_empty() {
                names.push(name.to_owned());
            }
        }
    }
    names
}

fn children_of(node: Node) -> Vec<Node> {
    crate::syntax::children(node)
}

fn object_body(node: Node) -> Option<Node> {
    if matches!(node.kind(), "object_type" | "interface_body") {
        return Some(node);
    }
    named_children(node)
        .into_iter()
        .find(|child| matches!(child.kind(), "object_type" | "interface_body"))
}

fn unwrap_type(mut node: Option<Node>) -> Option<Node> {
    while let Some(current) = node {
        if !matches!(current.kind(), "type_annotation" | "parenthesized_type") {
            return Some(current);
        }
        let named: Vec<Node> = named_children(current)
            .into_iter()
            .filter(|child| !child.is_extra())
            .collect();
        node = if named.len() == 1 {
            named.into_iter().next()
        } else {
            None
        };
    }
    None
}

pub(super) fn required_direct_methods(body: Node, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    if body.has_error() {
        return names;
    }
    for member in named_children(body) {
        if member.kind() != "method_signature" {
            continue;
        }
        if children_have_optional(member) {
            continue;
        }
        let Some(name) = member.child_by_field_name("name") else {
            continue;
        };
        if name.kind() != "property_identifier" {
            continue;
        }
        let name = text(name, source);
        if !names.iter().any(|seen| seen == name) {
            names.push(name.to_owned());
        }
    }
    names
}

fn children_have_optional(member: Node) -> bool {
    crate::syntax::children(member)
        .into_iter()
        .any(|child| matches!(child.kind(), "?" | "get" | "set"))
}

fn literal_key(node: Node, source: &str) -> String {
    let raw = text(node, source);
    raw.trim_matches(|ch| matches!(ch, '\'' | '"' | '`'))
        .to_owned()
}

fn root(mut node: Node) -> Node {
    while let Some(parent) = node.parent() {
        node = parent;
    }
    node
}
