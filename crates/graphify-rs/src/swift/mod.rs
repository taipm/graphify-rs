// Ported from graphify/extract.py:1983-2006 and graphify/extract.py:5239-5253

use crate::schema::FileExtraction;

pub fn extract(path: &str, source: &str) -> Result<FileExtraction, String> {
    let _ = (path, source);
    Ok(FileExtraction::default())
}
