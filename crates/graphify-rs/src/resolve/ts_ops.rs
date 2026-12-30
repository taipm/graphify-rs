#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
static OPS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn bump(count: u64) {
    #[cfg(test)]
    OPS.fetch_add(count, Ordering::Relaxed);
    #[cfg(not(test))]
    let _ = count;
}

#[cfg(test)]
fn reset() {
    OPS.store(0, Ordering::Relaxed);
}

#[cfg(test)]
fn count() -> u64 {
    OPS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process;

    use super::{count, reset};

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "graphify-rs-ts-ops-{name}-{}-{}",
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

    fn corpus(name: &str, files: usize) -> PathBuf {
        let root = scratch(name);
        for index in 0..files {
            put(
                &root,
                &format!("rs/m{index}.rs"),
                &format!("pub fn f{index}() -> i32 {{ {index} }}\n"),
            );
            put(
                &root,
                &format!("ts/f{index}.ts"),
                &format!(
                    "import {{ helper }} from './f{}'\nexport function helper() {{ return {index} }}\nexport function run() {{ return helper() }}\n",
                    (index + 1) % files
                ),
            );
        }
        root
    }

    fn ops_for(root: &Path) -> u64 {
        crate::set_experimental_ts(true);
        reset();
        let files = crate::discover::discover_with(root, true).files;
        let extracted = crate::extract_graph(root, &files);
        assert!(!extracted.graph.nodes.is_empty());
        count()
    }

    #[test]
    fn doubling_a_mixed_corpus_grows_resolution_ops_near_linearly() {
        let small = corpus("small", 40);
        let large = corpus("large", 80);
        let small_ops = ops_for(&small);
        let large_ops = ops_for(&large);
        let _ = fs::remove_dir_all(&small);
        let _ = fs::remove_dir_all(&large);
        assert!(small_ops > 0, "resolution counter stayed at zero");
        assert!(
            large_ops <= small_ops * 5 / 2,
            "doubling grew from {small_ops} ops to {large_ops} ops"
        );
    }
}
