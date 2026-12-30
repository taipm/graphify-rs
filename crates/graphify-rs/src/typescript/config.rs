// Ported from graphify/extractors/json_config.py:141-397

use std::path::Path;

use serde_json::Value;

use crate::ids::{file_stem, make_id, normalize_id};
use crate::schema::{Edge, FileExtraction, FileType, Node};
use crate::typescript::paths::{read_json, resolve_specifier};

const DEP_KEYS: [&str; 6] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
    "bundleDependencies",
    "bundledDependencies",
];

pub fn extract_config(root: &Path, path: &str, source: &str) -> Result<FileExtraction, String> {
    let data = serde_json::from_str::<Value>(source)
        .or_else(|_| serde_json::from_str(&crate::typescript::paths::strip_jsonc(source)))
        .map_err(|error| error.to_string())?;
    let Some(object) = data.as_object() else {
        return Ok(FileExtraction::default());
    };
    let stem = file_stem(path);
    let file_id = make_id(&[&stem]);
    let mut nodes = vec![Node {
        id: file_id.clone().into(),
        label: path.rsplit('/').next().unwrap_or(path).to_owned().into(),
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        ..Node::default()
    }];
    let mut edges = Vec::new();
    let mut walk = ConfigWalk {
        root,
        path,
        stem: &stem,
        nodes: &mut nodes,
        edges: &mut edges,
        pairs: 0,
    };
    walk.object(object, &file_id, None, 0);
    let _ = read_json;
    let _ = resolve_specifier;
    Ok(FileExtraction {
        nodes,
        edges,
        ..FileExtraction::default()
    })
}

struct ConfigWalk<'a> {
    root: &'a Path,
    path: &'a str,
    stem: &'a str,
    nodes: &'a mut Vec<Node>,
    edges: &'a mut Vec<Edge>,
    pairs: usize,
}

impl ConfigWalk<'_> {
    fn object(
        &mut self,
        object: &serde_json::Map<String, Value>,
        parent_id: &str,
        parent_key: Option<&str>,
        depth: usize,
    ) {
        if depth > 6 {
            return;
        }
        for (key, value) in object {
            if self.pairs >= 500 {
                return;
            }
            self.pairs += 1;
            if normalize_id(key).is_empty() {
                continue;
            }
            let key_id = match parent_key {
                Some(parent) => make_id(&[self.stem, parent, key]),
                None => make_id(&[self.stem, key]),
            };
            if key_id.is_empty() {
                continue;
            }
            push_node(self.nodes, &key_id, key, self.path);
            self.edges.push(contains(parent_id, &key_id, self.path));
            match value {
                Value::Object(child) => self.object(child, &key_id, Some(key), depth + 1),
                Value::String(text)
                    if parent_key.is_some_and(|parent| DEP_KEYS.contains(&parent)) =>
                {
                    let dep_id = make_id(&["ref", key]);
                    push_concept(self.nodes, &dep_id, key, self.path);
                    self.edges.push(import_edge(
                        &make_id(&[self.stem]),
                        &dep_id,
                        self.path,
                        "imports",
                    ));
                    self.edges.push(declares(&key_id, &dep_id, self.path));
                    if let Some(node) = self
                        .nodes
                        .iter_mut()
                        .find(|node| node.id.as_ref() == key_id)
                    {
                        let version = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        let version = if version.len() > 40 {
                            format!("{}...", &version[..37])
                        } else {
                            version
                        };
                        node.label = format!("{key}@{version}").into();
                    }
                }
                Value::String(text) if key == "extends" => {
                    if let Some(target) = local_extends(self.root, self.path, text) {
                        self.edges.push(extends_edge(
                            &make_id(&[self.stem]),
                            &make_id(&[&file_stem(&target)]),
                            self.path,
                        ));
                    } else if !text.is_empty() {
                        let ref_id = make_id(&["ref", text]);
                        push_concept(self.nodes, &ref_id, text, self.path);
                        self.edges
                            .push(extends_edge(&make_id(&[self.stem]), &ref_id, self.path));
                    }
                }
                _ => {}
            }
        }
    }
}

fn local_extends(root: &Path, path: &str, reference: &str) -> Option<String> {
    if !(reference.starts_with("./") || reference.starts_with("../")) {
        return None;
    }
    let start = root.join(path);
    let parent = start.parent()?;
    let candidate = parent.join(reference);
    let file = if candidate.is_file() {
        candidate
    } else if !reference.ends_with(".json") {
        let with_json =
            candidate.with_file_name(format!("{}.json", candidate.file_name()?.to_str()?));
        if with_json.is_file() {
            with_json
        } else {
            return None;
        }
    } else {
        return None;
    };
    file.strip_prefix(root)
        .ok()?
        .to_str()
        .map(|text| text.replace('\\', "/"))
}

fn push_node(nodes: &mut Vec<Node>, id: &str, label: &str, path: &str) {
    if nodes.iter().any(|node| node.id == id.into()) {
        return;
    }
    nodes.push(Node {
        id: id.to_owned().into(),
        label: label.to_owned().into(),
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        ..Node::default()
    });
}

fn push_concept(nodes: &mut Vec<Node>, id: &str, label: &str, path: &str) {
    if nodes.iter().any(|node| node.id == id.into()) {
        return;
    }
    nodes.push(Node {
        id: id.to_owned().into(),
        label: label.to_owned().into(),
        file_type: FileType::Concept,
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        ..Node::default()
    });
}

fn contains(source: &str, target: &str, path: &str) -> Edge {
    Edge {
        source: source.to_owned().into(),
        target: target.to_owned().into(),
        relation: "contains".to_owned().into(),
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        weight: Some(1.0),
        ..Edge::default()
    }
}

fn import_edge(source: &str, target: &str, path: &str, relation: &str) -> Edge {
    Edge {
        source: source.to_owned().into(),
        target: target.to_owned().into(),
        relation: relation.to_owned().into(),
        context: Some("import".to_owned()),
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        weight: Some(1.0),
        ..Edge::default()
    }
}

fn declares(source: &str, target: &str, path: &str) -> Edge {
    Edge {
        source: source.to_owned().into(),
        target: target.to_owned().into(),
        relation: "declares".to_owned().into(),
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        weight: Some(1.0),
        ..Edge::default()
    }
}

fn extends_edge(source: &str, target: &str, path: &str) -> Edge {
    Edge {
        source: source.to_owned().into(),
        target: target.to_owned().into(),
        relation: "extends".to_owned().into(),
        context: Some("import".to_owned()),
        source_file: path.to_owned().into(),
        source_location: Some("L1".to_owned()),
        weight: Some(1.0),
        ..Edge::default()
    }
}
