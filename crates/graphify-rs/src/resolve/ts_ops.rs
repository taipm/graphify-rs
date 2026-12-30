use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

static OPS: AtomicU64 = AtomicU64::new(0);
static REBUILDS: AtomicU64 = AtomicU64::new(0);
static OPS_GENS: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
static REBUILD_GENS: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

pub(crate) fn timing_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("GRAPHIFY_PHASE").is_some())
}

pub(crate) fn bump(count: u64) {
    OPS.fetch_add(count, Ordering::Relaxed);
    add_gen(&OPS_GENS, count);
}

pub(crate) fn note_index_rebuild() {
    REBUILDS.fetch_add(1, Ordering::Relaxed);
    add_gen(&REBUILD_GENS, 1);
}

pub(crate) fn phase(name: &str, started: Instant) {
    if timing_enabled() {
        eprintln!(
            "phase {name} {:.3} ops {} rebuilds {}",
            started.elapsed().as_secs_f64(),
            OPS.load(Ordering::Relaxed),
            REBUILDS.load(Ordering::Relaxed)
        );
    }
}

pub(crate) fn totals(extract_secs: f64, resolve_secs: f64) {
    if timing_enabled() {
        eprintln!("extract {extract_secs:.3}");
        eprintln!("resolve {resolve_secs:.3}");
    }
}

pub fn reset_counters() {
    OPS.store(0, Ordering::Relaxed);
    REBUILDS.store(0, Ordering::Relaxed);
    let generation = crate::resolve::ts_parse::generation();
    gens(&OPS_GENS)
        .get_or_insert_with(HashMap::new)
        .insert(generation, 0);
    gens(&REBUILD_GENS)
        .get_or_insert_with(HashMap::new)
        .insert(generation, 0);
}

pub fn ops() -> u64 {
    gen_count(&OPS_GENS)
}

pub fn rebuilds() -> u64 {
    gen_count(&REBUILD_GENS)
}

fn add_gen(store: &Mutex<Option<HashMap<u64, u64>>>, count: u64) {
    let generation = crate::resolve::ts_parse::generation();
    *gens(store)
        .get_or_insert_with(HashMap::new)
        .entry(generation)
        .or_insert(0) += count;
}

fn gen_count(store: &Mutex<Option<HashMap<u64, u64>>>) -> u64 {
    let generation = crate::resolve::ts_parse::generation();
    gens(store)
        .as_ref()
        .and_then(|counts| counts.get(&generation).copied())
        .unwrap_or(0)
}

fn gens(store: &Mutex<Option<HashMap<u64, u64>>>) -> MutexGuard<'_, Option<HashMap<u64, u64>>> {
    match store.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
fn reset() {
    reset_counters();
}

#[cfg(test)]
fn count() -> u64 {
    ops()
}

#[cfg(test)]
fn rebuild_count() -> u64 {
    rebuilds()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process;

    use super::{count, rebuild_count, reset};

    fn scratch(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "graphify-rs-ts-ops-{name}-{}-{}",
            process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root)?;
        Ok(root)
    }

    fn put(root: &Path, path: &str, text: &str) -> Result<(), Box<dyn std::error::Error>> {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)?;
        Ok(())
    }

    fn corpus(name: &str, files: usize) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let root = scratch(name)?;
        for index in 0..files {
            put(
                &root,
                &format!("rs/m{index}.rs"),
                &format!("pub fn f{index}() -> i32 {{ {index} }}\n"),
            )?;
            put(
                &root,
                &format!("ts/f{index}.ts"),
                &format!(
                    "import {{ helper }} from './f{}'\nexport function helper() {{ return {index} }}\nexport function run() {{ return helper() }}\n",
                    (index + 1) % files
                ),
            )?;
        }
        Ok(root)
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
    fn doubling_a_mixed_corpus_grows_resolution_ops_near_linearly()
    -> Result<(), Box<dyn std::error::Error>> {
        let small = corpus("small", 40)?;
        let large = corpus("large", 80)?;
        let small_ops = ops_for(&small);
        let large_ops = ops_for(&large);
        let _ = fs::remove_dir_all(&small);
        let _ = fs::remove_dir_all(&large);
        assert!(small_ops > 0, "resolution counter stayed at zero");
        assert!(
            large_ops <= small_ops * 5 / 2,
            "doubling grew from {small_ops} ops to {large_ops} ops"
        );
        Ok(())
    }

    fn class_corpus(name: &str, files: usize) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let root = scratch(name)?;
        for index in 0..files {
            put(
                &root,
                &format!("rs/m{index}.rs"),
                &format!("pub fn f{index}() -> i32 {{ {index} }}\n"),
            )?;
            let parent = (index + 1) % files;
            put(
                &root,
                &format!("ts/f{index}.ts"),
                &format!(
                    "import {{ Child{parent} }} from './f{parent}'\nexport class Child{index} extends Child{parent} {{\n  run() {{ return {index} }}\n}}\n"
                ),
            )?;
        }
        Ok(root)
    }

    #[test]
    fn index_rebuilds_stay_bounded_with_eight_threads() -> Result<(), Box<dyn std::error::Error>> {
        let root = class_corpus("rebuilds", 48)?;
        let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build()?;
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
        Ok(())
    }
}
