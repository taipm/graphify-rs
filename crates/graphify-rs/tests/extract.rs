use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs, process};

use graphify_rs::discover::{Language, discover};
use serde_json::Value;

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn put(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn extract(root: &Path, out: &Path, threads: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .arg("extract")
        .arg(root)
        .arg("--out")
        .arg(out)
        .env("RAYON_NUM_THREADS", threads)
        .output()
        .unwrap()
}

#[test]
fn discovery_honors_ignore_files_and_skips_symlinks() {
    let root = env::temp_dir().join(format!("graphify-rs-discovery-{}", process::id()));
    assert!(root.ancestors().all(|dir| !dir.join(".git").exists()));
    for path in [
        "src/lib.rs",
        "src-gen/x.rs",
        "py/app.py",
        "py/app.pyi",
        ".hidden/tool.py",
        "ignored/a.rs",
        "secret.py",
        "nested/kept.rs",
        "nested/dropped.rs",
        "notes.md",
        "target/debug/build.rs",
        "build/generated.rs",
        "node_modules/pkg/setup.py",
        "graphify-out/memo.py",
        ".git/hook.py",
    ] {
        put(&root, path, "");
    }
    put(&root, ".gitignore", "ignored/\n");
    put(&root, ".graphifyignore", "secret.py\n");
    put(&root, "nested/.gitignore", "dropped.rs\n");
    symlink(root.join("src/lib.rs"), root.join("link.rs")).unwrap();
    symlink(root.join("src"), root.join("linked")).unwrap();

    for in_repository in [true, false] {
        if !in_repository {
            fs::remove_dir_all(root.join(".git")).unwrap();
        }
        let found = discover(&root);
        let files: Vec<(&str, Language)> = found
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.language))
            .collect();
        assert_eq!(
            files,
            [
                (".hidden/tool.py", Language::Python),
                ("nested/kept.rs", Language::Rust),
                ("py/app.py", Language::Python),
                ("py/app.pyi", Language::Python),
                ("src-gen/x.rs", Language::Rust),
                ("src/lib.rs", Language::Rust),
            ],
            "in_repository: {in_repository}"
        );
        assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn output_is_identical_across_runs_and_thread_counts() {
    let parent = scratch("deterministic");
    let root = parent.join("repo");
    for index in 0..60 {
        put(&root, &format!("pkg{}/m{index}.rs", index % 7), "");
        put(&root, &format!("pkg{index}/mod.rs"), "");
    }
    let outputs: Vec<Vec<u8>> = ["1", "8", "8"]
        .iter()
        .enumerate()
        .map(|(run, threads)| {
            let out = parent.join(format!("out{run}"));
            let output = extract(&root, &out, threads);
            assert!(output.status.success(), "{output:?}");
            let names: Vec<_> = fs::read_dir(&out)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert!(
                names.iter().any(|name| name == "graph.json"),
                "graph.json missing"
            );
            assert!(
                names
                    .iter()
                    .all(|name| name == "graph.json" || name == "cache"),
                "temporary file left behind: {names:?}"
            );
            fs::read(out.join("graph.json")).unwrap()
        })
        .collect();
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[1], outputs[2]);
    assert!(!root.join("graphify-out").exists());

    let graph: Value = serde_json::from_slice(&outputs[0]).unwrap();
    let nodes = graph["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 120);
    assert!(nodes.is_sorted_by_key(|node| node["id"].as_str().unwrap()));
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn typescript_output_is_identical_across_thread_counts() {
    let parent = scratch("ts-deterministic");
    let root = parent.join("repo");
    for index in 0..24 {
        put(
            &root,
            &format!("src/f{index}.ts"),
            &format!(
                "import {{ helper }} from './f{}'\nexport function helper() {{ return {index} }}\nexport function run() {{ return helper() }}\n",
                (index + 1) % 24
            ),
        );
    }
    let outputs: Vec<Vec<u8>> = ["1", "2", "8"]
        .iter()
        .enumerate()
        .map(|(run, threads)| {
            let out = parent.join(format!("out{run}"));
            let output = Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
                .arg("extract")
                .arg(&root)
                .arg("--out")
                .arg(&out)
                .arg("--experimental-ts")
                .env("RAYON_NUM_THREADS", threads)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            fs::read(out.join("graph.json")).unwrap()
        })
        .collect();
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[1], outputs[2]);
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn existing_graph_is_replaced() {
    let parent = scratch("replace");
    let root = parent.join("repo");
    put(&root, "a.py", "");
    put(&parent, "out/graph.json", "stale");
    assert!(extract(&root, &parent.join("out"), "2").status.success());
    let graph: Value =
        serde_json::from_slice(&fs::read(parent.join("out/graph.json")).unwrap()).unwrap();
    assert_eq!(graph["nodes"][0]["id"], "a");
    fs::remove_dir_all(parent).unwrap();
}

#[test]
fn symlinked_out_directory_is_rejected_even_with_a_trailing_slash() {
    let parent = scratch("out-symlink");
    let root = parent.join("repo");
    put(&root, "a.py", "");
    put(&parent, "victim/graph.json", "keep");
    symlink(parent.join("victim"), parent.join("link")).unwrap();
    for out in ["link", "link/", "link/."] {
        assert!(
            !extract(&root, &parent.join(out), "1").status.success(),
            "{out}"
        );
    }
    assert_eq!(
        fs::read_to_string(parent.join("victim/graph.json")).unwrap(),
        "keep"
    );
    fs::remove_dir_all(parent).unwrap();
}
