// Ported from graphify/extractors/blood_ts.py:90-230

use tree_sitter::Node;

use crate::blood::names::unraw;

pub fn text<'t>(node: Node<'t>, source: &'t str) -> &'t str {
    source.get(node.byte_range()).unwrap_or_default()
}

pub fn children(node: Node) -> Vec<Node> {
    node.children(&mut node.walk()).collect()
}

pub fn named_children(node: Node) -> Vec<Node> {
    node.named_children(&mut node.walk()).collect()
}

fn fields<'t>(node: Node<'t>, field: &str) -> Vec<Node<'t>> {
    node.children_by_field_name(field, &mut node.walk())
        .collect()
}

const NAME_TOKENS: [&str; 2] = ["identifier", "raw_identifier"];

pub fn name_field(node: Node, source: &str) -> Vec<String> {
    fields(node, "name")
        .into_iter()
        .filter(|child| child.is_named() && NAME_TOKENS.contains(&child.kind()))
        .map(|child| unraw(text(child, source)))
        .collect()
}

pub fn ns_segments(node: Node, source: &str) -> Vec<String> {
    named_children(node)
        .into_iter()
        .filter(|child| NAME_TOKENS.contains(&child.kind()))
        .map(|child| unraw(text(child, source)))
        .collect()
}

pub fn recovered_before_keyword(node: Node, keyword: &str, source: &str) -> bool {
    for child in children(node) {
        if child.is_error() || child.kind() == "ERROR" {
            return true;
        }
        if !child.is_named() && text(child, source) == keyword {
            return false;
        }
    }
    false
}

pub fn kw_line(node: Node, keyword: &str, source: &str) -> usize {
    children(node)
        .into_iter()
        .find(|child| !child.is_named() && text(*child, source) == keyword)
        .map_or(node.start_position().row + 1, |child| {
            child.start_position().row + 1
        })
}

pub fn find_body_block(node: Node) -> Option<Node> {
    if let Some(body) = node.child_by_field_name("body") {
        return Some(body);
    }
    let end = node.end_byte();
    let mut found: Option<Node> = None;
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        for child in children(current) {
            if child.kind() == "block" && child.end_byte() == end {
                found = Some(match found {
                    Some(previous) if previous.start_byte() <= child.start_byte() => previous,
                    _ => child,
                });
            }
            stack.push(child);
        }
    }
    found
}

pub fn iter_call_exprs(node: Node) -> Vec<Node> {
    let mut calls = Vec::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        let kids = children(current);
        for child in kids.into_iter().rev() {
            if child.kind() == "call_expr" || child.kind() == "generic_call_expr" {
                calls.push(child);
            }
            stack.push(child);
        }
    }
    calls.reverse();
    calls
}

pub fn is_raw(node: Node) -> bool {
    node.kind() == "raw_identifier"
}

pub fn pure_path_segments(node: Node, source: &str) -> Option<Vec<String>> {
    match node.kind() {
        "member_expr" => {
            let base = pure_path_segments(node.child_by_field_name("object")?, source)?;
            let property = node.child_by_field_name("property")?;
            if !NAME_TOKENS.contains(&property.kind()) {
                return None;
            }
            let mut segments = base;
            segments.push(unraw(text(property, source)));
            Some(segments)
        }
        "primary" => {
            let named = named_children(node);
            match named.as_slice() {
                [child] => pure_path_segments(*child, source),
                _ => None,
            }
        }
        "path" => {
            let mut segments = Vec::new();
            for segment in children(node) {
                if segment.kind() != "path_segment" {
                    continue;
                }
                let ident = children(segment)
                    .into_iter()
                    .find(|child| NAME_TOKENS.contains(&child.kind()))?;
                segments.push(unraw(text(ident, source)));
            }
            (!segments.is_empty()).then_some(segments)
        }
        kind if NAME_TOKENS.contains(&kind) => Some(vec![unraw(text(node, source))]),
        _ => None,
    }
}

pub struct Callee {
    pub name: String,
    pub is_member: bool,
    pub is_raw: bool,
    pub segments: Option<Vec<String>>,
}

pub fn callee(function: Node, source: &str) -> Option<Callee> {
    let segments = pure_path_segments(function, source);
    if function.kind() == "member_expr" {
        let property = function.child_by_field_name("property")?;
        if !NAME_TOKENS.contains(&property.kind()) {
            return None;
        }
        return Some(Callee {
            name: unraw(text(property, source)),
            is_member: true,
            is_raw: is_raw(property),
            segments,
        });
    }
    let mut node = function;
    if node.kind() == "primary" {
        node = children(node)
            .into_iter()
            .find(|child| child.kind() == "path")?;
    }
    if node.kind() != "path" {
        return None;
    }
    let mut idents = Vec::new();
    for segment in children(node) {
        if segment.kind() != "path_segment" {
            continue;
        }
        if let Some(ident) = children(segment)
            .into_iter()
            .find(|child| NAME_TOKENS.contains(&child.kind()))
        {
            idents.push(ident);
        }
    }
    let last = *idents.last()?;
    Some(Callee {
        name: unraw(text(last, source)),
        is_member: idents.len() > 1,
        is_raw: is_raw(last),
        segments,
    })
}

pub fn last_name_end(node: Node) -> usize {
    fields(node, "name")
        .into_iter()
        .filter(|child| child.is_named())
        .map(|child| child.end_byte())
        .next_back()
        .unwrap_or(node.start_byte())
}
