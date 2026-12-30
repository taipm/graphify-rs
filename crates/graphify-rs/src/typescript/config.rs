// Ported from graphify/extractors/json_config.py:141-397

use serde_json::Value;

use crate::ids::{file_stem, make_id, normalize_id};
use crate::schema::{Edge, FileExtraction, FileType, Node};

const MAX_BYTES: usize = 1_048_576;
const MAX_DEPTH: usize = 6;
const MAX_PAIRS: usize = 500;
const DEP_KEYS: [&str; 6] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
    "bundleDependencies",
    "bundledDependencies",
];

pub fn extract_config(path: &str, source: &str) -> Result<FileExtraction, String> {
    if source.len() > MAX_BYTES {
        return Ok(FileExtraction::default());
    }
    let parsed = serde_json::from_str::<Value>(source)
        .or_else(|_| serde_json::from_str(&crate::typescript::paths::strip_jsonc(source)))
        .map_err(|error| error.to_string())?;
    let Value::Object(root) = parsed else {
        return Ok(FileExtraction::default());
    };
    let mut extractor = ConfigExtractor::new(path, source);
    extractor.walk_object(&root, &extractor.file_id.clone(), None, 0);
    Ok(FileExtraction {
        nodes: extractor.nodes,
        edges: extractor.edges,
        ..FileExtraction::default()
    })
}

struct ConfigExtractor<'a> {
    path: &'a str,
    source: &'a str,
    file_id: String,
    stem: String,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    seen: std::collections::HashSet<String>,
    pairs: usize,
}

impl<'a> ConfigExtractor<'a> {
    fn new(path: &'a str, source: &'a str) -> Self {
        let stem = file_stem(path);
        let file_id = make_id(&[&stem]);
        let mut extractor = Self {
            path,
            source,
            file_id: file_id.clone(),
            stem,
            nodes: Vec::new(),
            edges: Vec::new(),
            seen: std::collections::HashSet::new(),
            pairs: 0,
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        extractor.add_node(&file_id, name, 1, FileType::Code);
        extractor
    }

    fn walk_object(
        &mut self,
        object: &serde_json::Map<String, Value>,
        parent_nid: &str,
        parent_key: Option<&str>,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for (key, value) in object {
            if self.pairs >= MAX_PAIRS {
                return;
            }
            self.pairs += 1;
            if normalize_id(key).is_empty() {
                continue;
            }
            let key_nid = match parent_key {
                Some(parent) => make_id(&[&self.stem, parent, key]),
                None => make_id(&[&self.stem, key]),
            };
            if key_nid.is_empty() {
                continue;
            }
            let line = key_line(self.source, key, parent_key);
            self.add_node(&key_nid, key, line, FileType::Code);
            self.add_edge(parent_nid, &key_nid, "contains", line, None);
            match value {
                Value::Object(child) => {
                    self.walk_object(child, &key_nid, Some(key), depth + 1);
                }
                Value::Array(items) if key == "extends" => {
                    self.extends_array(&key_nid, items, line);
                }
                Value::String(text) => {
                    self.string_value(parent_nid, &key_nid, parent_key, key, text, line)
                }
                _ => {}
            }
        }
    }

    fn extends_array(&mut self, key_nid: &str, items: &[Value], line: usize) {
        for item in items {
            let Some(reference) = item.as_str().filter(|text| !text.is_empty()) else {
                continue;
            };
            let ref_nid = make_id(&["ref", reference]);
            if ref_nid.is_empty() {
                continue;
            }
            self.add_node(&ref_nid, reference, line, FileType::Concept);
            self.add_edge(key_nid, &ref_nid, "extends", line, Some("import"));
        }
    }

    fn string_value(
        &mut self,
        parent_nid: &str,
        key_nid: &str,
        parent_key: Option<&str>,
        key: &str,
        text: &str,
        line: usize,
    ) {
        if key == "extends" && !text.is_empty() {
            let ref_nid = make_id(&["ref", text]);
            if !ref_nid.is_empty() {
                self.add_node(&ref_nid, text, line, FileType::Concept);
                self.add_edge(
                    &self.file_id.clone(),
                    &ref_nid,
                    "extends",
                    line,
                    Some("import"),
                );
            }
            return;
        }
        if key == "$ref" && !text.is_empty() {
            let ref_nid = make_id(&["ref", text]);
            if !ref_nid.is_empty() {
                self.add_edge(parent_nid, &ref_nid, "references", line, None);
            }
            return;
        }
        if parent_key.is_some_and(|parent| DEP_KEYS.contains(&parent)) && !text.trim().is_empty() {
            let dep_nid = make_id(&["ref", key]);
            if dep_nid.is_empty() {
                return;
            }
            self.add_node(&dep_nid, key, line, FileType::Concept);
            self.add_edge(
                &self.file_id.clone(),
                &dep_nid,
                "imports",
                line,
                Some("import"),
            );
            self.add_edge(key_nid, &dep_nid, "declares", line, None);
            let version = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let version = if version.len() > 40 {
                format!("{}...", &version[..37])
            } else {
                version
            };
            if let Some(node) = self.nodes.iter_mut().find(|node| node.id == key_nid) {
                node.label = format!("{key}@{version}");
            }
        }
    }

    fn add_node(&mut self, id: &str, label: &str, line: usize, file_type: FileType) {
        if id.is_empty() || !self.seen.insert(id.to_owned()) {
            return;
        }
        self.nodes.push(Node {
            id: id.to_owned(),
            label: label.to_owned(),
            file_type,
            source_file: if file_type == FileType::Concept {
                String::new()
            } else {
                self.path.to_owned()
            },
            source_location: Some(format!("L{line}")),
            external: file_type == FileType::Concept,
            node_type: (file_type == FileType::Concept).then(|| "external".to_owned()),
            ..Node::default()
        });
    }

    fn add_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        line: usize,
        context: Option<&str>,
    ) {
        if source.is_empty() || target.is_empty() || source == target {
            return;
        }
        self.edges.push(Edge {
            source: source.to_owned(),
            target: target.to_owned(),
            relation: relation.to_owned(),
            context: context.map(str::to_owned),
            source_file: self.path.to_owned(),
            source_location: Some(format!("L{line}")),
            weight: Some(1.0),
            confidence_score: Some(1.0),
            ..Edge::default()
        });
    }
}

fn key_line(source: &str, key: &str, parent_key: Option<&str>) -> usize {
    let needle = format!("\"{key}\"");
    if let Some(parent) = parent_key {
        let parent_needle = format!("\"{parent}\"");
        if let Some(parent_at) = source.find(&parent_needle) {
            let rest = &source[parent_at + parent_needle.len()..];
            if let Some(found) = rest.find(&needle) {
                return line_of(source, parent_at + parent_needle.len() + found);
            }
        }
    }
    source
        .find(&needle)
        .map(|at| line_of(source, at))
        .unwrap_or(1)
}

fn line_of(source: &str, byte: usize) -> usize {
    source[..byte.min(source.len())]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}
