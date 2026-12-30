use std::fs;
use std::path::Path;

use crate::blood;
use crate::cargo;
use crate::discover::{Language, SourceFile};
use crate::python;
use crate::rust;
use crate::schema::FileExtraction;
use crate::swift;
use crate::typescript;

fn normalize_newlines(source: &str) -> String {
    if source.contains('\r') {
        source.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        source.to_owned()
    }
}

pub fn extract_file(root: &Path, file: &SourceFile) -> Result<FileExtraction, String> {
    let bytes = fs::read(root.join(&file.path)).map_err(|error| error.to_string())?;
    extract_bytes(root, file, &bytes)
}

pub fn extract_bytes(
    root: &Path,
    file: &SourceFile,
    bytes: &[u8],
) -> Result<FileExtraction, String> {
    let source = std::str::from_utf8(bytes).map_err(|error| error.to_string());
    source
        .and_then(|source| match file.language {
            Language::Rust => rust::extract(&file.path, source),
            Language::Python => python::extract(root, &file.path, source),
            Language::Blood => {
                let normalized = normalize_newlines(source);
                blood::extract(&file.path, &normalized)
            }
            Language::Swift => swift::extract(&file.path, source),
            Language::TypeScript => typescript::extract(root, &file.path, source),
            Language::Config => typescript::extract_config(root, &file.path, source),
            Language::Cargo => cargo::extract(&file.path, source),
        })
        .map(|mut extraction| {
            extraction.intern_strings();
            extraction
        })
        .map_err(|error| format!("skipped {}: {error}", file.path))
}
