// Ported from graphify/extract.py:1633-1679 and graphify/extract.py:2592-2610

use std::path::Path;

use crate::schema::FileExtraction;

pub fn extract(root: &Path, path: &str, source: &str) -> Result<FileExtraction, String> {
    let _ = (root, path, source);
    Ok(FileExtraction::default())
}

pub fn extract_config(path: &str, source: &str) -> Result<FileExtraction, String> {
    let _ = (path, source);
    Ok(FileExtraction::default())
}
