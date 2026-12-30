pub mod blood;
pub mod build;
mod builtins;
pub mod cache;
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

use std::path::Path;

use rayon::prelude::*;

use crate::discover::SourceFile;
use crate::extract::extract_file;
use crate::schema::{FileExtraction, GraphJson};

#[derive(Debug)]
pub struct Extracted {
    pub graph: GraphJson,
    pub warnings: Vec<String>,
}

pub fn extract_graph(root: &Path, files: &[SourceFile]) -> Extracted {
    extract_graph_in(root, files, &root.join("graphify-out"))
}

pub fn extract_graph_in(root: &Path, files: &[SourceFile], out_dir: &Path) -> Extracted {
    let python_scope = python_scope(files);
    let outcomes: Vec<Result<FileExtraction, String>> = files
        .par_iter()
        .map(|file| extract_cached(root, out_dir, file, &python_scope))
        .collect();
    let mut extractions = Vec::with_capacity(outcomes.len());
    let mut warnings = Vec::new();
    for outcome in outcomes {
        match outcome {
            Ok(extraction) => extractions.push(extraction),
            Err(warning) => warnings.push(warning),
        }
    }
    Extracted {
        graph: build::build(vec![resolve::resolve(root, extractions)]),
        warnings,
    }
}

fn extract_cached(
    root: &Path,
    out_dir: &Path,
    file: &SourceFile,
    python_scope: &str,
) -> Result<FileExtraction, String> {
    let Ok(bytes) = std::fs::read(root.join(&file.path)) else {
        return extract_file(root, file);
    };
    let scope = if file.language == crate::discover::Language::Python {
        python_scope
    } else {
        ""
    };
    if let Some(cached) = cache::load(out_dir, &file.path, file.language, &bytes, scope) {
        return Ok(cached);
    }
    let extraction = extract::extract_bytes(root, file, &bytes)?;
    cache::store(
        out_dir,
        &file.path,
        file.language,
        &bytes,
        scope,
        &extraction,
    );
    Ok(extraction)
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
