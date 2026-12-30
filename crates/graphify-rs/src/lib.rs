pub mod blood;
pub mod build;
mod builtins;
pub mod cache;
pub mod cargo;
pub mod discover;
pub mod extract;
pub mod grammars;
pub mod graph;
pub mod ids;
pub mod python;
pub mod resolve;
pub mod rust;
pub mod schema;
pub mod swift;
mod syntax;
pub mod typescript;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static EXPERIMENTAL_TS: AtomicBool = AtomicBool::new(false);

pub fn set_experimental_ts(enabled: bool) {
    EXPERIMENTAL_TS.store(enabled, Ordering::Relaxed);
}

pub fn experimental_ts() -> bool {
    EXPERIMENTAL_TS.load(Ordering::Relaxed)
}

use rayon::prelude::*;

use crate::discover::SourceFile;
use crate::extract::extract_file;
use crate::schema::{FileExtraction, GraphJson};

#[derive(Debug)]
pub struct Extracted {
    pub graph: GraphJson,
    pub warnings: Vec<String>,
    pub extracted_files: usize,
}

pub fn extract_graph(root: &Path, files: &[SourceFile]) -> Extracted {
    extract_graph_in(root, files, &root.join("graphify-out"))
}

pub fn reset_resolution_counters() {
    resolve::ts_ops::reset_counters();
}

pub fn resolution_ops() -> u64 {
    resolve::ts_ops::ops()
}

pub fn resolution_rebuilds() -> u64 {
    resolve::ts_ops::rebuilds()
}

pub fn extract_graph_in(root: &Path, files: &[SourceFile], out_dir: &Path) -> Extracted {
    crate::resolve::ts_parse::clear_parse_cache();
    reset_resolution_counters();
    let generation = crate::resolve::ts_parse::generation();
    let python_scope = python_scope(files);
    let extract_started = std::time::Instant::now();
    let outcomes: Vec<(bool, Result<FileExtraction, String>)> = files
        .par_iter()
        .map(|file| {
            crate::resolve::ts_parse::enter(generation);
            extract_cached(root, out_dir, file, &python_scope)
        })
        .collect();
    let extract_secs = extract_started.elapsed().as_secs_f64();
    crate::resolve::ts_ops::phase("extract", extract_started);
    let mut extractions = Vec::with_capacity(outcomes.len());
    let mut warnings = Vec::new();
    let mut extracted_files = 0;
    for (extracted, outcome) in outcomes {
        if extracted {
            extracted_files += 1;
        }
        match outcome {
            Ok(extraction) => extractions.push(extraction),
            Err(warning) => warnings.push(warning),
        }
    }
    crate::resolve::ts_parse::enter(generation);
    let resolve_started = std::time::Instant::now();
    let resolved = resolve::resolve(root, extractions);
    let resolve_secs = resolve_started.elapsed().as_secs_f64();
    crate::resolve::ts_ops::phase("resolve", resolve_started);
    Extracted {
        graph: {
            let started = std::time::Instant::now();
            let graph = build::build(vec![resolved]);
            crate::resolve::ts_ops::phase("build", started);
            crate::resolve::ts_ops::totals(extract_secs, resolve_secs);
            graph
        },
        warnings,
        extracted_files,
    }
}

fn extract_cached(
    root: &Path,
    out_dir: &Path,
    file: &SourceFile,
    python_scope: &str,
) -> (bool, Result<FileExtraction, String>) {
    let Ok(bytes) = std::fs::read(root.join(&file.path)) else {
        return (true, extract_file(root, file));
    };
    let scope = if file.language == crate::discover::Language::Python {
        python_scope
    } else {
        ""
    };
    if let Some(cached) = cache::load(out_dir, &file.path, file.language, &bytes, scope) {
        return (false, Ok(cached));
    }
    let extraction = match extract::extract_bytes(root, file, &bytes) {
        Ok(extraction) => extraction,
        Err(warning) => return (true, Err(warning)),
    };
    cache::store(
        out_dir,
        &file.path,
        file.language,
        &bytes,
        scope,
        &extraction,
    );
    (true, Ok(extraction))
}

fn python_scope(files: &[SourceFile]) -> String {
    let mut paths: Vec<&str> = files
        .iter()
        .filter(|file| file.language == crate::discover::Language::Python)
        .map(|file| file.path.as_str())
        .collect();
    paths.sort_unstable();
    paths.join("\n")
}
