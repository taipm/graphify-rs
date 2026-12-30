use std::path::{Path, PathBuf};
use std::time::Instant;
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
fn mixed_language_resolution_stays_within_the_time_bound() {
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
    let started = Instant::now();
    graphify_rs::set_experimental_ts(true);
    let extracted = extract_graph(&root, &discover_with(&root, true).files);
    let elapsed = started.elapsed();
    assert!(
        extracted.graph.nodes.len() > rust_files,
        "mixed fixture produced too few nodes"
    );
    assert!(
        elapsed.as_secs_f64() < 5.0,
        "mixed extraction took {:.3}s",
        elapsed.as_secs_f64()
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn large_mixed_corpus_stays_within_the_time_bound() {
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
    let started = Instant::now();
    graphify_rs::set_experimental_ts(true);
    let extracted = extract_graph(&root, &discover_with(&root, true).files);
    let elapsed = started.elapsed();
    assert!(
        extracted.graph.nodes.len() > rust_files * 8,
        "large mixed fixture produced too few nodes"
    );
    let bound = if cfg!(debug_assertions) { 20.0 } else { 5.0 };
    assert!(
        elapsed.as_secs_f64() < bound,
        "large mixed extraction took {:.3}s",
        elapsed.as_secs_f64()
    );
    let _ = fs::remove_dir_all(root);
}
