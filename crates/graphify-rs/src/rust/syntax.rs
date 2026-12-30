// Ported from graphify/extractors/rust.py:332-380

use tree_sitter::Node;

use crate::rust::names::PRIMITIVE_TYPES;

pub fn text<'t>(node: Node<'t>, source: &'t str) -> &'t str {
    source.get(node.byte_range()).unwrap_or_default()
}

pub fn field_text<'t>(node: Node<'t>, field: &str, source: &'t str) -> Option<&'t str> {
    node.child_by_field_name(field)
        .map(|child| text(child, source))
        .filter(|text| !text.is_empty())
}

pub fn line(node: Node) -> usize {
    node.start_position().row + 1
}

pub fn children(node: Node) -> Vec<Node> {
    node.children(&mut node.walk()).collect()
}

pub fn named_children(node: Node) -> Vec<Node> {
    node.named_children(&mut node.walk()).collect()
}

pub fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    children(node)
        .into_iter()
        .find(|child| child.kind() == kind)
}

pub fn starts_uppercase(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

pub fn first_segment(path: &str) -> &str {
    let segment = path.split("::").next().unwrap_or_default();
    segment.split('<').next().unwrap_or_default().trim()
}

pub fn last_segment(path: &str) -> String {
    let mut depth = 0_usize;
    let mut kept = String::with_capacity(path.len());
    for c in strip_reference(path.trim()).chars() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => kept.push(c),
            _ => {}
        }
    }
    kept.rsplit("::")
        .map(str::trim)
        .find(|segment| !segment.is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn strip_reference(path: &str) -> &str {
    let Some(referent) = path.strip_prefix('&') else {
        return strip_word(path, "dyn").unwrap_or(path);
    };
    let referent = referent.trim_start();
    let unscoped = referent
        .strip_prefix('\'')
        .and_then(|rest| rest.split_once(char::is_whitespace))
        .map_or(referent, |(_, rest)| rest.trim_start());
    strip_word(unscoped, "mut").unwrap_or(unscoped)
}

fn strip_word<'p>(path: &'p str, word: &str) -> Option<&'p str> {
    let rest = path.strip_prefix(word)?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim_start())
}

pub fn qualifier_type(path: &str) -> Option<String> {
    let last = last_segment(path);
    (starts_uppercase(&last) || PRIMITIVE_TYPES.contains(&last.as_str())).then_some(last)
}

pub fn unwrap_receiver(mut node: Node) -> Option<Node> {
    loop {
        node = match node.kind() {
            "parenthesized_expression" => node.named_child(0)?,
            "reference_expression" => node.child_by_field_name("value")?,
            _ => return Some(node),
        };
    }
}
