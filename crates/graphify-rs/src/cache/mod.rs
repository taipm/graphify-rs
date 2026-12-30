// Ported from graphify/cache.py:609-731 and graphify/cache.py:1494-1608

mod record;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::discover::Language;
use crate::schema::{CACHE_FACTS_VERSION, FileExtraction, GRAPHIFY_VERSION};

const CACHE_SCHEMA: &str = "v1";
const GRAMMAR_VERSIONS: &str = "rust-0.24.2-python-0.25.0-swift-0.7.6-typescript-0.23.2";
const EXTRACTOR_REVISION: &str = "r2";

#[derive(Debug, Serialize, Deserialize)]
struct CacheEntry {
    path: String,
    language: String,
    sha256: String,
    extraction: serde_json::Value,
}

pub fn content_key(path: &str, language: Language, bytes: &[u8], scope: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update([0]);
    hasher.update(language_name(language).as_bytes());
    hasher.update([0]);
    hasher.update(scope.as_bytes());
    hasher.update([0]);
    hasher.update(bytes);
    hex_digest(hasher.finalize().as_slice())
}

pub fn load(
    out_dir: &Path,
    path: &str,
    language: Language,
    bytes: &[u8],
    scope: &str,
) -> Option<FileExtraction> {
    if out_dir.is_symlink() {
        return None;
    }
    let digest = content_key(path, language, bytes, scope);
    let entry_path = entry_path(out_dir, &digest);
    let text = fs::read_to_string(entry_path).ok()?;
    let entry: CacheEntry = serde_json::from_str(&text).ok()?;
    if entry.path != path || entry.language != language_name(language) || entry.sha256 != digest {
        return None;
    }
    record::decode(entry.extraction)
}

pub fn store(
    out_dir: &Path,
    path: &str,
    language: Language,
    bytes: &[u8],
    scope: &str,
    extraction: &FileExtraction,
) {
    if out_dir.is_symlink() {
        return;
    }
    let digest = content_key(path, language, bytes, scope);
    let Some(extraction) = record::encode(extraction) else {
        return;
    };
    let entry = CacheEntry {
        path: path.to_owned(),
        language: language_name(language).to_owned(),
        sha256: digest.clone(),
        extraction,
    };
    let Ok(payload) = serde_json::to_vec(&entry) else {
        return;
    };
    let dir = cache_dir(out_dir);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let destination = dir.join(format!("{digest}.json"));
    let nonce = TEMP_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = dir.join(format!(".{digest}.{}.{nonce}.tmp", process::id()));
    let written = write_atomic(&temp, &destination, &payload);
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
}

pub fn cache_dir(out_dir: &Path) -> PathBuf {
    out_dir.join("cache").join("graphify-rs").join(namespace())
}

static TEMP_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn namespace() -> String {
    let mode = if crate::experimental_ts() {
        "ts"
    } else {
        "nots"
    };
    format!(
        "{CACHE_SCHEMA}-{GRAPHIFY_VERSION}-{EXTRACTOR_REVISION}-f{CACHE_FACTS_VERSION}-{GRAMMAR_VERSIONS}-{mode}"
    )
}

fn entry_path(out_dir: &Path, digest: &str) -> PathBuf {
    cache_dir(out_dir).join(format!("{digest}.json"))
}

fn language_name(language: Language) -> &'static str {
    match language {
        Language::Rust => "rust",
        Language::Python => "python",
        Language::Blood => "blood",
        Language::Swift => "swift",
        Language::TypeScript => "typescript",
        Language::Config => "config",
        Language::Cargo => "cargo",
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write_atomic(temp: &Path, destination: &Path, payload: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    file.write_all(payload)?;
    file.write_all(b"\n")?;
    file.flush()?;
    fs::rename(temp, destination)
}
