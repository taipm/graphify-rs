use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const MAIN_HASH: &str = "35e13c13d4501846df887d0557231e5d9152a91404a17d3fbbae8b0bcd44957a";

fn scratch() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("thread-hash-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn put(root: &Path, path: &str, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    let path = root.join(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn fixture(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for index in 0..12 {
        let next = (index + 1) % 12;
        put(
            root,
            &format!("ts/f{index}.ts"),
            &format!(
                "import {{ Child{next} }} from './f{next}'\nexport class Child{index} extends Child{next} {{\n  run() {{ return helper{index}() }}\n}}\nexport function helper{index}() {{ return {index} }}\n"
            ),
        )?;
        put(
            root,
            &format!("swift/T{index}.swift"),
            &format!(
                "protocol P{index} {{ func run() }}\nclass C{index}: P{index} {{\n  func run() {{ helper{index}() }}\n  func helper{index}() {{}}\n}}\n"
            ),
        )?;
    }
    Ok(())
}

fn graph_hash(
    root: &Path,
    out: &Path,
    threads: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_graphify-rs"))
        .arg("extract")
        .arg(root)
        .arg("--out")
        .arg(out)
        .arg("--experimental-ts")
        .env("RAYON_NUM_THREADS", threads)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let bytes = fs::read(out.join("graph.json"))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[test]
fn mixed_ts_swift_hash_matches_main_on_one_and_eight_threads()
-> Result<(), Box<dyn std::error::Error>> {
    let parent = scratch()?;
    let root = parent.join("repo");
    fixture(&root)?;
    let one = graph_hash(&root, &parent.join("out1"), "1")?;
    let eight = graph_hash(&root, &parent.join("out8"), "8")?;
    assert_eq!(one, eight);
    assert_eq!(one, MAIN_HASH);
    fs::remove_dir_all(parent)?;
    Ok(())
}
