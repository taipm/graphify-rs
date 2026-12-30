use std::path::{Path, PathBuf};
use std::{env, fs, process};

use graphify_rs::discover::discover_with;
use graphify_rs::extract_graph;

fn scratch(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!(
        "graphify-rs-ts-perf-{name}-{}-{}",
        process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn put(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn mixed_language_resolution_stays_within_the_ops_bound() {
    let root = scratch("perf");
    let ts_files = 350;
    let rust_files = 700;
    for index in 0..ts_files {
        put(
            &root,
            &format!("ts/f{index}.ts"),
            &format!(
                "import {{ helper }} from './f{}'\nexport function helper() {{ return {index} }}\nexport function run() {{ return helper() }}\n",
                (index + 1) % ts_files
            ),
        );
    }
    for index in 0..rust_files {
        let body = (0..8)
            .map(|item| format!("pub fn f{index}_{item}() -> i32 {{ {item} }}"))
            .collect::<Vec<_>>()
            .join("\n");
        put(&root, &format!("rs/m{index}.rs"), &format!("{body}\n"));
    }
    graphify_rs::set_experimental_ts(true);
    let extracted = extract_graph(&root, &discover_with(&root, true).files);
    let ops = graphify_rs::resolution_ops();
    let rebuilds = graphify_rs::resolution_rebuilds();
    assert!(
        extracted.graph.nodes.len() > rust_files,
        "mixed fixture produced too few nodes"
    );
    assert!(ops > 0, "resolution counter stayed at zero");
    assert!(ops <= 200_000, "mixed extraction used {ops} resolution ops");
    assert!(
        rebuilds <= 12,
        "mixed extraction rebuilt indexes {rebuilds} times"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn large_mixed_corpus_stays_within_the_ops_bound() {
    let root = scratch("perf-large");
    let rust_files = 2500;
    let ts_files = 650;
    for index in 0..rust_files {
        let body = (0..16)
            .map(|item| format!("pub fn f{index}_{item}() -> i32 {{ {item} }}"))
            .collect::<Vec<_>>()
            .join("\n");
        put(&root, &format!("rs/m{index}.rs"), &format!("{body}\n"));
    }
    for index in 0..ts_files {
        put(
            &root,
            &format!("ts/f{index}.ts"),
            &format!(
                "export function helper{index}() {{ return {index} }}\nexport class Box{index} {{ value() {{ return helper{index}() }} }}\n"
            ),
        );
    }
    for barrel in (0..ts_files).step_by(10) {
        let exports = (barrel..(barrel + 10).min(ts_files))
            .map(|index| format!("export {{ helper{index} }} from './f{index}'"))
            .collect::<Vec<_>>()
            .join("\n");
        put(
            &root,
            &format!("ts/barrel{barrel}.ts"),
            &format!("{exports}\nexport * from './f{barrel}'\n"),
        );
    }
    for index in 0..ts_files {
        let barrel = (index / 10) * 10;
        put(
            &root,
            &format!("ts/use{index}.ts"),
            &format!(
                "import {{ helper{barrel} }} from './barrel{barrel}'\nexport function run{index}() {{ return helper{barrel}() }}\n"
            ),
        );
    }
    graphify_rs::set_experimental_ts(true);
    let extracted = extract_graph(&root, &discover_with(&root, true).files);
    let ops = graphify_rs::resolution_ops();
    let rebuilds = graphify_rs::resolution_rebuilds();
    assert!(
        extracted.graph.nodes.len() > rust_files * 8,
        "large mixed fixture produced too few nodes"
    );
    assert!(ops > 0, "resolution counter stayed at zero");
    assert!(
        ops <= 1_150_000,
        "large mixed extraction used {ops} resolution ops"
    );
    assert!(
        rebuilds <= 12,
        "large mixed extraction rebuilt indexes {rebuilds} times"
    );
    let _ = fs::remove_dir_all(root);
}
