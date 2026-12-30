#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::{Mutex, MutexGuard};

#[cfg(test)]
static OPS: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
static REBUILDS: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

pub(crate) fn bump(count: u64) {
    #[cfg(test)]
    OPS.fetch_add(count, Ordering::Relaxed);
    #[cfg(not(test))]
    let _ = count;
}

pub(crate) fn note_index_rebuild() {
    #[cfg(test)]
    {
        let generation = crate::resolve::ts_parse::generation();
        let mut rebuilds = rebuilds();
        let counts = rebuilds.get_or_insert_with(HashMap::new);
        *counts.entry(generation).or_insert(0) += 1;
    }
}

#[cfg(test)]
fn rebuilds() -> MutexGuard<'static, Option<HashMap<u64, u64>>> {
    match REBUILDS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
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
fn rebuild_count() -> u64 {
    let generation = crate::resolve::ts_parse::generation();
    rebuilds()
        .as_ref()
        .and_then(|counts| counts.get(&generation).copied())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process;

    use super::{count, rebuild_count, reset};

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

    fn class_corpus(name: &str, files: usize) -> PathBuf {
        let root = scratch(name);
        for index in 0..files {
            put(
                &root,
                &format!("rs/m{index}.rs"),
                &format!("pub fn f{index}() -> i32 {{ {index} }}\n"),
            );
            let parent = (index + 1) % files;
            put(
                &root,
                &format!("ts/f{index}.ts"),
                &format!(
                    "import {{ Child{parent} }} from './f{parent}'\nexport class Child{index} extends Child{parent} {{\n  run() {{ return {index} }}\n}}\n"
                ),
            );
        }
        root
    }

    #[test]
    fn index_rebuilds_stay_bounded_with_eight_threads() {
        let root = class_corpus("rebuilds", 48);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(8)
            .build()
            .unwrap();
        crate::set_experimental_ts(true);
        let rebuilds = pool.install(|| {
            let files = crate::discover::discover_with(&root, true).files;
            let extracted = crate::extract_graph(&root, &files);
            assert!(!extracted.graph.nodes.is_empty());
            rebuild_count()
        });
        let _ = fs::remove_dir_all(&root);
        assert!(rebuilds > 0, "index rebuild counter stayed at zero");
        assert!(
            rebuilds <= 8,
            "index rebuilt {rebuilds} times with 8 threads"
        );
    }
}
