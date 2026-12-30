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
pub mod typescript;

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
    let outcomes: Vec<Result<FileExtraction, String>> = files
        .par_iter()
        .map(|file| extract_cached(root, file))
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

fn extract_cached(root: &Path, file: &SourceFile) -> Result<FileExtraction, String> {
    let Ok(bytes) = std::fs::read(root.join(&file.path)) else {
        return extract_file(root, file);
    };
    if let Some(cached) = cache::load(root, &file.path, &bytes) {
        return Ok(cached);
    }
    let extraction = extract_file(root, file)?;
    cache::store(root, &file.path, &bytes, &extraction);
    Ok(extraction)
}
