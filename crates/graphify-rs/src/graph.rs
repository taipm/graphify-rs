use std::path::{Path, PathBuf};
use std::{fs, io};

const EMPTY_GRAPH: &str = r#"{
  "directed": false,
  "multigraph": false,
  "graph": {
    "schema_version": 1,
    "graphify_version": "0.9.137"
  },
  "nodes": [],
  "links": [],
  "hyperedges": []
}
"#;

pub fn write_empty(root: &Path) -> io::Result<PathBuf> {
    let out_dir = root.join("graphify-out");
    let path = out_dir.join("graph.json");
    if out_dir.is_symlink() || path.is_symlink() {
        return Err(io::Error::other("refusing to write through a symlink"));
    }
    fs::create_dir_all(&out_dir)?;
    fs::write(&path, EMPTY_GRAPH)?;
    Ok(path)
}
