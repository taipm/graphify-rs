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
        nodes.iter().map(|node| node.id.clone()).collect();
    for (index, line) in source.lines().enumerate() {
        let stripped = line.trim();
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
                id: id.clone(),
                label,
                file_type: FileType::Rationale,
                source_file: path.to_owned(),
                source_location: Some(format!("L{}", index + 1)),
                ..Node::default()
            });
        }
        edges.push(Edge {
            source: id,
            target: file_id.to_owned(),
            relation: "rationale_for".to_owned(),
            source_file: path.to_owned(),
            source_location: Some(format!("L{}", index + 1)),
            weight: Some(1.0),
            ..Edge::default()
        });
    }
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
