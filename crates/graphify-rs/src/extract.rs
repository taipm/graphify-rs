use std::fs;
use std::path::Path;

use crate::discover::{Language, SourceFile};
use crate::ids::{file_stem, make_id};
use crate::rust;
use crate::schema::{FileExtraction, Node};

pub fn extract_file(root: &Path, file: &SourceFile) -> Result<FileExtraction, String> {
    match file.language {
        Language::Rust => fs::read_to_string(root.join(&file.path))
            .map_err(|error| error.to_string())
            .and_then(|source| rust::extract(&file.path, &source))
            .map_err(|error| format!("skipped {}: {error}", file.path)),
        Language::Python => Ok(file_node(&file.path)),
    }
}

fn file_node(path: &str) -> FileExtraction {
    let node = Node {
        id: make_id(&[&file_stem(path)]),
        label: path.rsplit('/').next().unwrap_or(path).to_owned(),
        source_file: path.to_owned(),
        source_location: Some("L1".to_owned()),
        ..Node::default()
    };
    FileExtraction {
        nodes: vec![node],
        ..FileExtraction::default()
    }
}
