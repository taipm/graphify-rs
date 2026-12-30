// Ported from graphify/cache.py:609-731 and graphify/cache.py:1494-1608

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::schema::FileExtraction;

pub fn content_key(path: &str, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update([0]);
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn load(_root: &Path, path: &str, bytes: &[u8]) -> Option<FileExtraction> {
    let _ = content_key(path, bytes);
    None
}

pub fn store(_root: &Path, _path: &str, _bytes: &[u8], _extraction: &FileExtraction) {}
