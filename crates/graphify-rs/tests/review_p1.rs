use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, process};

use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn graphify(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .args(args)
        .output()
        .unwrap()
}

fn extract(root: &Path, out: &Path) -> Vec<u8> {
    let output = graphify(&[
        "extract",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
    fs::read(out.join("graph.json")).unwrap()
}

fn update(root: &Path, out: &Path) -> Vec<u8> {
    let output = graphify(&[
        "update",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
    fs::read(out.join("graph.json")).unwrap()
}

#[test]
fn nested_swift_type_paths_match_upstream() {
    let root = scratch("p1-nested");
    fs::write(
        root.join("Math.swift"),
        "struct Math {\n    struct Stats {\n        struct Average {}\n    }\n}\n",
    )
    .unwrap();
    let graph: Value = serde_json::from_slice(&extract(&root, &root.join("out"))).unwrap();
    let paths: Vec<(String, String)> = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| {
            let path = node.get("metadata")?.get("type_path")?.as_str()?;
            Some((node["label"].as_str()?.to_owned(), path.to_owned()))
        })
        .collect();
    assert!(paths.contains(&("Stats".to_owned(), "Math.Stats".to_owned())));
    assert!(paths.contains(&("Average".to_owned(), "Math.Stats.Average".to_owned())));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn python_update_after_adding_a_module_matches_fresh_extract() {
    let root = scratch("p1-python-add");
    fs::create_dir_all(root.join("pkg")).unwrap();
    fs::write(root.join("pkg/__init__.py"), "").unwrap();
    fs::write(
        root.join("pkg/user.py"),
        "from pkg import helper\n\ndef run():\n    return helper()\n",
    )
    .unwrap();
    let out = root.join("out");
    extract(&root, &out);
    fs::write(root.join("pkg/helper.py"), "def helper():\n    return 1\n").unwrap();
    let updated = update(&root, &out);
    let fresh = extract(&root, &root.join("fresh"));
    assert_eq!(updated, fresh);
    fs::remove_dir_all(root).unwrap();
}
