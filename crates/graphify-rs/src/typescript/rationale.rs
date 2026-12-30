// Ported from graphify/extract.py:2786-2886

use crate::ids::{file_stem, make_id};
use crate::schema::{Edge, FileType, Node};

const PREFIXES: [&str; 14] = [
    "// NOTE:",
    "// IMPORTANT:",
    "// HACK:",
    "// WHY:",
    "// RATIONALE:",
    "// TODO:",
    "// FIXME:",
    "* NOTE:",
    "* IMPORTANT:",
    "* HACK:",
    "* WHY:",
    "* RATIONALE:",
    "* TODO:",
    "* FIXME:",
];

pub fn extract(
    path: &str,
    source: &str,
    file_id: &str,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) {
    let stem = file_stem(path);
    let mut seen: std::collections::HashSet<String> =
        nodes.iter().map(|node| node.id.to_string()).collect();
    let mut seen_docs = std::collections::HashSet::new();
    for (index, line) in source.lines().enumerate() {
        let stripped = line.trim();
        if comment_line(line) {
            for label in doc_refs(stripped) {
                if !seen_docs.insert(label.clone()) {
                    continue;
                }
                let id = make_id(&["docref", &label]);
                let id = if seen.contains(&id) {
                    make_id(&[path, "docref", &label])
                } else {
                    id
                };
                if seen.insert(id.clone()) {
                    nodes.push(Node {
                        id: id.clone().into(),
                        label: label.clone().into(),
                        file_type: FileType::Concept,
                        source_file: path.to_owned().into(),
                        source_location: Some(format!("L{}", index + 1)),
                        ..Node::default()
                    });
                }
                edges.push(Edge {
                    source: file_id.to_owned().into(),
                    target: id.into(),
                    relation: "cites".to_owned().into(),
                    source_file: path.to_owned().into(),
                    source_location: Some(format!("L{}", index + 1)),
                    weight: Some(1.0),
                    ..Edge::default()
                });
            }
        }
        if !PREFIXES.iter().any(|prefix| stripped.starts_with(prefix)) {
            continue;
        }
        let text = stripped
            .trim_start_matches(['/', '*', ' '])
            .trim()
            .to_owned();
        let label = shorten(&text);
        let id = make_id(&[&stem, "rationale", &(index + 1).to_string()]);
        if seen.insert(id.clone()) {
            nodes.push(Node {
                id: id.clone().into(),
                label: label.into(),
                file_type: FileType::Rationale,
                source_file: path.to_owned().into(),
                source_location: Some(format!("L{}", index + 1)),
                ..Node::default()
            });
        }
        edges.push(Edge {
            source: id.into(),
            target: file_id.to_owned().into(),
            relation: "rationale_for".to_owned().into(),
            source_file: path.to_owned().into(),
            source_location: Some(format!("L{}", index + 1)),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
}

fn comment_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*')
}

fn doc_refs(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let kind = if starts_with_ignore_case(&chars, index, "ADR") {
            "ADR"
        } else if starts_with_ignore_case(&chars, index, "RFC") {
            "RFC"
        } else {
            index += 1;
            continue;
        };
        let mut cursor = index + 3;
        if chars.get(cursor) == Some(&'-') || chars.get(cursor) == Some(&' ') {
            cursor += 1;
        }
        let start = cursor;
        while chars.get(cursor).is_some_and(|ch| ch.is_ascii_digit()) {
            cursor += 1;
        }
        let digits = cursor - start;
        if digits == 0 || digits > 5 {
            index += 1;
            continue;
        }
        let number: String = chars[start..cursor].iter().collect();
        if kind == "ADR" {
            found.push(format!("ADR-{number:0>4}"));
        } else {
            found.push(format!("RFC-{number}"));
        }
        index = cursor;
    }
    found
}

fn starts_with_ignore_case(chars: &[char], index: usize, word: &str) -> bool {
    word.chars().enumerate().all(|(offset, expected)| {
        chars
            .get(index + offset)
            .is_some_and(|ch| ch.eq_ignore_ascii_case(&expected))
    })
}

fn shorten(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 80 {
        return flat;
    }
    let mut out = String::new();
    for word in flat.split(' ') {
        let next = if out.is_empty() {
            word.to_owned()
        } else {
            format!("{out} {word}")
        };
        if next.chars().count() > 79 {
            break;
        }
        out = next;
    }
    if out.is_empty() {
        flat.chars().take(79).collect::<String>() + "…"
    } else {
        out + "…"
    }
}
