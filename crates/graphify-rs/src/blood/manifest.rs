// Ported from graphify/extractors/blood.py:541-568

use tree_sitter::Node;

use crate::blood::Extract;
use crate::blood::syntax::{children, named_children, text};
use crate::ids::make_id;

pub fn is_manifest(root: Node) -> bool {
    named_children(root)
        .into_iter()
        .any(|child| child.kind() == "manifest_item")
}

pub fn extract_manifest(extract: &mut Extract<'_, '_>, root: Node) {
    let Some(item) = named_children(root)
        .into_iter()
        .find(|child| child.kind() == "manifest_item")
    else {
        return;
    };
    let Some(head) = children(item)
        .into_iter()
        .find(|child| !child.is_named() && child.kind() != "{" && child.kind() != "}")
    else {
        return;
    };
    let head_name = text(head, extract.source);
    if head_name.is_empty() {
        return;
    }
    let line = head.start_position().row + 1;
    let body = text(item, extract.source);
    let label = if head_name == "Package" {
        package_name(body).unwrap_or_else(|| head_name.to_owned())
    } else {
        head_name.to_owned()
    };
    let nid = make_id(&[&extract.stem, head_name]);
    extract.add_node(&nid, &label, line);
    extract.add_edge(&extract.file_id.clone(), &nid, "contains", line, None);
    for (dep, dep_line) in deps(extract.source, item) {
        let dep_nid = make_id(&["pkg", &dep]);
        extract.add_node(&dep_nid, &dep, dep_line);
        extract.add_edge(&nid, &dep_nid, "imports", dep_line, Some("dependency"));
    }
}

fn package_name(body: &str) -> Option<String> {
    name_fields(body).into_iter().next().map(|(name, _)| name)
}

fn deps(source: &str, item: Node) -> Vec<(String, usize)> {
    let body = text(item, source);
    let Some(start) = find_deps_list(body) else {
        return Vec::new();
    };
    let list = &body[start..];
    let end = match_bracket(list).unwrap_or(list.len());
    name_fields(&list[..end])
        .into_iter()
        .map(|(name, offset)| {
            let absolute = item.start_byte() + start + offset;
            (name, line_of(source, absolute))
        })
        .collect()
}

fn find_deps_list(body: &str) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if body[i..].starts_with("deps") {
            let before_ok = i == 0 || !is_word_byte(bytes[i - 1]);
            let mut j = i + 4;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if before_ok && j < bytes.len() && bytes[j] == b':' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'[' {
                    return Some(j);
                }
            }
        }
        i += 1;
    }
    None
}

fn match_bracket(list: &str) -> Option<usize> {
    let mut depth = 0;
    for (index, c) in list.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + c.len_utf8());
                }
            }
            _ => {}
        }
    }
    None
}

fn name_fields(fragment: &str) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    let bytes = fragment.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if fragment[i..].starts_with("name") {
            let before_ok = i == 0 || !is_word_byte(bytes[i - 1]);
            let mut j = i + 4;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if before_ok && j < bytes.len() && bytes[j] == b':' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'"' {
                    let start = j + 1;
                    if let Some(end) = fragment[start..].find(['"', '\n'])
                        && fragment.as_bytes()[start + end] == b'"'
                    {
                        found.push((fragment[start..start + end].to_owned(), start));
                        i = start + end + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    found
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn line_of(source: &str, byte: usize) -> usize {
    source[..byte.min(source.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}
