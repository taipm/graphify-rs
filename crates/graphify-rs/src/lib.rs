pub mod build;
pub mod discover;
pub mod extract;
pub mod grammars;
pub mod graph;
pub mod ids;
pub mod schema;

use rayon::prelude::*;

use crate::discover::SourceFile;
use crate::extract::extract_file;
use crate::schema::{FileExtraction, GraphJson};

pub fn extract_graph(files: &[SourceFile]) -> GraphJson {
    let extractions: Vec<FileExtraction> = files.par_iter().map(extract_file).collect();
    build::build(extractions)
}
