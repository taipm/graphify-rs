use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover;
use serde_json::Value;

fn scratch() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = env::temp_dir().join(format!("graphify-rs-pkg-storage-{}", process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root)?;
    Ok(root)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[test]
fn package_nodes_are_not_call_targets() -> Result<(), Box<dyn std::error::Error>> {
    let root = scratch()?;
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pkg_storage"),
        &root,
    )?;
    let extracted = graphify_rs::extract_graph(&root, &discover(&root).files);
    let graph: Value = serde_json::to_value(&extracted.graph)?;
    let _ = fs::remove_dir_all(&root);

    let package = graph["nodes"]
        .as_array()
        .ok_or("graph nodes missing")?
        .iter()
        .find(|node| node["id"] == "pkg_storage")
        .ok_or("missing pkg_storage")?;
    assert_eq!(package["label"], "storage");
    assert_eq!(package["type"], "package");

    let calls_to_package: Vec<&Value> = graph["links"]
        .as_array()
        .ok_or("graph links missing")?
        .iter()
        .filter(|edge| edge["relation"] == "calls" && edge["target"] == "pkg_storage")
        .collect();
    assert!(
        calls_to_package.is_empty(),
        "package node pkg_storage was used as a call target: {calls_to_package:?}"
    );
    Ok(())
}
