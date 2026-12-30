// Ported from graphify/detect.py:2224-2644 and graphify/detect.py:553-560

use std::path::Path;

use ignore::{DirEntry, WalkBuilder};

const SKIPPED_DIRS: [&str; 5] = [".git", "target", "node_modules", "graphify-out", "build"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    Python,
    Blood,
    Swift,
    TypeScript,
    Config,
    Cargo,
}

impl Language {
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        if name == "package.json"
            || name == "jsconfig.json"
            || name == "tsconfig.json"
            || (name.starts_with("tsconfig.") && name.ends_with(".json"))
        {
            return Some(Self::Config);
        }
        if name.eq_ignore_ascii_case("cargo.toml") {
            return Some(Self::Cargo);
        }
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "rs" => Some(Self::Rust),
            "py" | "pyi" => Some(Self::Python),
            "blood" => Some(Self::Blood),
            "swift" => Some(Self::Swift),
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => Some(Self::TypeScript),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub language: Language,
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub files: Vec<SourceFile>,
    pub warnings: Vec<String>,
}

pub fn discover(root: &Path) -> Discovery {
    discover_with(root, false)
}

pub fn discover_with(root: &Path, experimental_ts: bool) -> Discovery {
    let mut discovery = Discovery::default();
    let in_repository = is_in_repository(root);
    let walk = WalkBuilder::new(root)
        .hidden(false)
        .ignore(false)
        .parents(in_repository)
        .require_git(in_repository)
        .add_custom_ignore_filename(".graphifyignore")
        .follow_links(false)
        .filter_entry(|entry| !is_skipped_dir(entry))
        .build();
    for entry in walk {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                discovery.warnings.push(format!("could not scan: {error}"));
                continue;
            }
        };
        if !entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
        {
            continue;
        }
        let Some(language) = Language::from_path(entry.path()) else {
            continue;
        };
        if !experimental_ts && matches!(language, Language::TypeScript | Language::Config) {
            continue;
        }
        match relative_posix_path(root, entry.path()) {
            Some(path) => discovery.files.push(SourceFile { path, language }),
            None => discovery.warnings.push(format!(
                "skipped a path that is not UTF-8: {}",
                entry.path().display()
            )),
        }
    }
    discovery.files.sort_by(|a, b| a.path.cmp(&b.path));
    discovery
}

fn is_in_repository(root: &Path) -> bool {
    root.canonicalize().is_ok_and(|root| {
        root.ancestors()
            .any(|ancestor| ancestor.join(".git").exists())
    })
}

fn is_skipped_dir(entry: &DirEntry) -> bool {
    entry.depth() > 0
        && entry
            .file_type()
            .is_some_and(|file_type| file_type.is_dir())
        && entry
            .file_name()
            .to_str()
            .is_some_and(|name| SKIPPED_DIRS.contains(&name))
}

fn relative_posix_path(root: &Path, path: &Path) -> Option<String> {
    let segments: Option<Vec<&str>> = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect();
    Some(segments?.join("/"))
}
