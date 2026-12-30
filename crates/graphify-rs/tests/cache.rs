use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs, process};

use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture_copy(name: &str) -> PathBuf {
    let root = scratch(name);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust");
    copy_tree(&fixture, &root);
    root
}

fn graphify(args: &[&str]) -> Output {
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

fn cache_entries(out: &Path) -> Vec<PathBuf> {
    let cache = out.join("cache").join("graphify-rs");
    let mut files = Vec::new();
    collect_json(&cache, &mut files);
    files
}

fn collect_json(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            collect_json(&path, files);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            files.push(path);
        }
    }
}

fn node_sources(graph: &[u8]) -> Vec<String> {
    let value: Value = serde_json::from_slice(graph).unwrap();
    value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| node["source_file"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn update_after_edit_matches_fresh_extract() {
    let parent = scratch("cache-edit");
    let root = parent.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust"),
        &root,
    );
    let warm_out = parent.join("warm");
    extract(&root, &warm_out);
    assert!(!cache_entries(&warm_out).is_empty());
    assert!(!root.join("graphify-out").exists());

    let edited = root.join("loose/src/other.rs");
    let mut source = fs::read_to_string(&edited).unwrap();
    source.push_str("\npub fn graphify_cache_probe() -> u32 { 7 }\n");
    fs::write(&edited, source).unwrap();

    let updated = update(&root, &warm_out);

    let fresh_root = parent.join("fresh");
    copy_tree(&root, &fresh_root);
    let fresh = extract(&fresh_root, &parent.join("fresh-out"));
    assert_eq!(updated, fresh);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn unchanged_update_reextracts_nothing() {
    let parent = scratch("cache-hits");
    let root = parent.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/python"),
        &root,
    );
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/swift"),
        &root.join("swift"),
    );
    let out = parent.join("out");
    let files = graphify_rs::discover::discover(&root).files;
    let first = graphify_rs::extract_graph_in(&root, &files, &out);
    assert!(first.extracted_files > 0);
    let second = graphify_rs::extract_graph_in(&root, &files, &out);
    assert_eq!(second.extracted_files, 0);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn python_and_swift_updates_match_fresh_extract() {
    for fixture in ["python", "swift"] {
        let parent = scratch(&format!("cache-{fixture}"));
        let root = parent.join("repo");
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(fixture),
            &root,
        );
        let out = parent.join("out");
        extract(&root, &out);
        let edited = if fixture == "python" {
            root.join("pkg/util.py")
        } else {
            root.join("Sources/Demo/Counter.swift")
        };
        let mut source = fs::read_to_string(&edited).unwrap();
        source.push('\n');
        fs::write(&edited, source).unwrap();
        let updated = update(&root, &out);
        let fresh = extract(&root, &parent.join("fresh"));
        assert_eq!(updated, fresh, "{fixture} modify");
        if fixture == "python" {
            fs::write(root.join("pkg/added.py"), "VALUE = 1\n").unwrap();
            let added = update(&root, &out);
            let fresh_add = extract(&root, &parent.join("fresh-add"));
            assert_eq!(added, fresh_add, "python add");
            fs::remove_file(root.join("pkg/added.py")).unwrap();
            let deleted = update(&root, &out);
            let fresh_delete = extract(&root, &parent.join("fresh-delete"));
            assert_eq!(deleted, fresh_delete, "python delete");
        }
        fs::remove_dir_all(parent).unwrap();
    }
}

#[test]
fn unchanged_update_matches_full_extract() {
    let root = fixture_copy("cache-noop");
    let out = root.join("graphify-out");
    let first = extract(&root, &out);
    let second = update(&root, &out);
    assert_eq!(first, second);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn corrupt_cache_entry_is_a_miss() {
    let parent = scratch("cache-corrupt");
    let root = parent.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust"),
        &root,
    );
    let out = parent.join("out");
    extract(&root, &out);
    let entries = cache_entries(&out);
    assert!(!entries.is_empty());
    fs::write(&entries[0], "{").unwrap();

    let updated = update(&root, &out);
    let fresh_root = parent.join("fresh");
    copy_tree(&root, &fresh_root);
    let fresh = extract(&fresh_root, &parent.join("fresh-out"));
    assert_eq!(updated, fresh);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn deleted_file_nodes_disappear() {
    let parent = scratch("cache-delete");
    let root = parent.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust"),
        &root,
    );
    let out = parent.join("out");
    let before = extract(&root, &out);
    assert!(
        node_sources(&before)
            .iter()
            .any(|source| source == "loose/src/other.rs")
    );

    fs::remove_file(root.join("loose/src/other.rs")).unwrap();
    let updated = update(&root, &out);
    assert!(
        node_sources(&updated)
            .iter()
            .all(|source| source != "loose/src/other.rs")
    );

    let fresh_root = parent.join("fresh");
    copy_tree(&root, &fresh_root);
    let fresh = extract(&fresh_root, &parent.join("fresh-out"));
    assert_eq!(updated, fresh);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn update_rebuilds_a_cache_written_before_python_uses() {
    let parent = scratch("cache-old-python-uses");
    let root = parent.join("repo");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/python_inferred/uses"),
        &root,
    );
    let warm_out = parent.join("warm");
    extract(&root, &warm_out);

    let cache_root = warm_out.join("cache").join("graphify-rs");
    let current = fs::read_dir(&cache_root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let old = cache_root.join("v1-0.9.137-r2-rust-0.24.2-python-0.25.0-swift-0.7.6");
    fs::rename(&current, &old).unwrap();
    for entry in fs::read_dir(&old).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        record["extraction"]
            .as_object_mut()
            .unwrap()
            .remove("python_uses");
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    }

    let updated = update(&root, &warm_out);
    let fresh = extract(&root, &parent.join("fresh"));
    assert_eq!(updated, fresh);
    let graph: Value = serde_json::from_slice(&updated).unwrap();
    assert!(
        graph["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["relation"] == "uses"),
        "the uses fixture must emit a uses edge"
    );
    fs::remove_dir_all(parent).unwrap();
}
