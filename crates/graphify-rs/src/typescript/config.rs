// Ported from graphify/extractors/json_config.py:141-220

use crate::ids::{file_stem, make_id};
use crate::schema::{Edge, FileExtraction, Node};

pub fn extract(path: &str, source: &str) -> Result<FileExtraction, String> {
    let value: serde_json::Value =
        serde_json::from_str(source).map_err(|error| error.to_string())?;
    let stem = file_stem(path);
    let file_id = make_id(&[&stem]);
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut nodes = vec![Node {
        id: file_id.clone(),
        label: name.to_owned(),
        source_file: path.to_owned(),
        source_location: Some("L1".to_owned()),
        ..Node::default()
    }];
    let mut edges = Vec::new();
    if let Some(object) = value.as_object() {
        for key in object.keys() {
            add_key(path, &file_id, key, &mut nodes, &mut edges);
            if key == "compilerOptions"
                && let Some(options) = object.get(key).and_then(serde_json::Value::as_object)
            {
                let parent = make_id(&[&file_id, key]);
                for option in options.keys() {
                    add_key(path, &parent, option, &mut nodes, &mut edges);
                    if option == "paths"
                        && let Some(map) =
                            options.get(option).and_then(serde_json::Value::as_object)
                    {
                        let paths = make_id(&[&file_id, option]);
                        let owner = make_id(&[&parent, option]);
                        for alias in map.keys() {
                            let id = make_id(&[&paths, alias]);
                            nodes.push(Node {
                                id: id.clone(),
                                label: alias.to_owned(),
                                source_file: path.to_owned(),
                                source_location: Some("L1".to_owned()),
                                ..Node::default()
                            });
                            edges.push(Edge {
                                source: owner.clone(),
                                target: id,
                                relation: "contains".to_owned(),
                                source_file: path.to_owned(),
                                source_location: Some("L1".to_owned()),
                                weight: Some(1.0),
                                ..Edge::default()
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(FileExtraction {
        nodes,
        edges,
        ..FileExtraction::default()
    })
}

fn add_key(path: &str, parent: &str, key: &str, nodes: &mut Vec<Node>, edges: &mut Vec<Edge>) {
    let id = make_id(&[parent, key]);
    nodes.push(Node {
        id: id.clone(),
        label: key.to_owned(),
        source_file: path.to_owned(),
        source_location: Some("L1".to_owned()),
        ..Node::default()
    });
    edges.push(Edge {
        source: parent.to_owned(),
        target: id,
        relation: "contains".to_owned(),
        source_file: path.to_owned(),
        source_location: Some("L1".to_owned()),
        weight: Some(1.0),
        ..Edge::default()
    });
}
