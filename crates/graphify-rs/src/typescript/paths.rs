// Ported from graphify/extractors/resolution.py:56-125 and graphify/extractors/resolution.py:941-1044

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const RESOLVE_EXTS: [&str; 8] = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];
const INDEX_FILES: [&str; 6] = [
    "index.ts",
    "index.tsx",
    "index.js",
    "index.jsx",
    "index.mjs",
    "index.cjs",
];

pub fn is_js_ts(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs")
    )
}

pub fn resolve_specifier(root: &Path, from_file: &str, raw: &str) -> Option<String> {
    let specifier = raw.split(['?', '#']).next().unwrap_or(raw);
    if specifier.is_empty() {
        return None;
    }
    let start = root.join(from_file);
    let start_dir = start.parent().unwrap_or(root);
    if specifier.starts_with('.') {
        return relative_file(root, &start_dir.join(specifier));
    }
    if let Some(hit) = alias_hit(root, start_dir, specifier)
        && let Some(file) = relative_file(root, &hit)
    {
        return Some(file);
    }
    None
}

pub fn external_id(raw: &str) -> String {
    let package = if raw.starts_with('.') {
        raw.to_owned()
    } else if raw.starts_with('@') {
        raw.split('/').take(2).collect::<Vec<_>>().join("/")
    } else {
        raw.split('/').next().unwrap_or(raw).to_owned()
    };
    crate::ids::make_id(&["ref", &package])
}

fn relative_file(root: &Path, candidate: &Path) -> Option<String> {
    let resolved = resolve_js_path(candidate);
    if !resolved.is_file() {
        return None;
    }
    let relative = resolved.strip_prefix(root).ok()?;
    Some(
        relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn resolve_js_path(candidate: &Path) -> PathBuf {
    let candidate = normalize(candidate);
    if candidate.is_file() {
        return candidate;
    }
    if candidate.extension().and_then(|ext| ext.to_str()) == Some("js") {
        for ext in ["ts", "tsx"] {
            let swapped = candidate.with_extension(ext);
            if swapped.is_file() {
                return swapped;
            }
        }
    } else if candidate.extension().and_then(|ext| ext.to_str()) == Some("jsx") {
        let swapped = candidate.with_extension("tsx");
        if swapped.is_file() {
            return swapped;
        }
    }
    if let Some(name) = candidate.file_name().and_then(|name| name.to_str()) {
        for ext in RESOLVE_EXTS {
            let with_ext = candidate.with_file_name(format!("{name}{ext}"));
            if with_ext.is_file() {
                return with_ext;
            }
        }
    }
    if candidate.is_dir() {
        for index in INDEX_FILES {
            let path = candidate.join(index);
            if path.is_file() {
                return path;
            }
        }
    }
    if let Some(name) = candidate.file_name().and_then(|name| name.to_str()) {
        let declaration = candidate.with_file_name(format!("{name}.d.ts"));
        if declaration.is_file() {
            return declaration;
        }
    }
    candidate
}

fn alias_hit(root: &Path, start_dir: &Path, specifier: &str) -> Option<PathBuf> {
    let config = find_config(root, start_dir)?;
    let aliases = read_aliases(&config);
    let (base, targets) = match_alias(specifier, &aliases)?;
    for target in targets {
        let mapped = if target.contains('*') {
            target.replacen('*', &base, 1)
        } else {
            target
        };
        let resolved = resolve_js_path(Path::new(&mapped));
        if resolved.is_file() {
            return Some(resolved);
        }
    }
    None
}

fn find_config(root: &Path, start: &Path) -> Option<PathBuf> {
    let mut current = start.to_path_buf();
    loop {
        for name in ["tsconfig.json", "jsconfig.json"] {
            let path = current.join(name);
            if path.is_file() {
                return Some(path);
            }
        }
        if current == root || !current.pop() {
            return None;
        }
    }
}

fn read_aliases(config: &Path) -> HashMap<String, Vec<String>> {
    let mut aliases = HashMap::new();
    let Some(data) = read_json(config) else {
        return aliases;
    };
    if let Some(extends) = data.get("extends").and_then(|value| value.as_str())
        && !extends.starts_with('@')
    {
        let parent = config.parent().unwrap_or(config).join(extends);
        let parent = if parent.extension().is_none() {
            parent.with_extension("json")
        } else {
            parent
        };
        if parent.is_file() {
            aliases.extend(read_aliases(&parent));
        }
    }
    let options = data.get("compilerOptions");
    let base_url = options
        .and_then(|value| value.get("baseUrl"))
        .and_then(|value| value.as_str())
        .unwrap_or(".");
    let paths_base = config.parent().unwrap_or(config).join(base_url);
    if let Some(paths) = options
        .and_then(|value| value.get("paths"))
        .and_then(|value| value.as_object())
    {
        for (alias, targets) in paths {
            let mapped: Vec<String> = targets
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|target| target.as_str())
                .map(|target| paths_base.join(target).to_string_lossy().into_owned())
                .collect();
            if !mapped.is_empty() {
                aliases.insert(alias.clone(), mapped);
            }
        }
    }
    aliases
}

fn match_alias(
    specifier: &str,
    aliases: &HashMap<String, Vec<String>>,
) -> Option<(String, Vec<String>)> {
    if let Some(targets) = aliases.get(specifier) {
        return Some((String::new(), targets.clone()));
    }
    let mut best: Option<(usize, String, Vec<String>)> = None;
    for (pattern, targets) in aliases {
        let Some((prefix, _)) = pattern.split_once('*') else {
            continue;
        };
        if specifier.starts_with(prefix)
            && best
                .as_ref()
                .is_none_or(|(length, _, _)| prefix.len() > *length)
        {
            best = Some((
                prefix.len(),
                specifier[prefix.len()..].to_owned(),
                targets.clone(),
            ));
        }
    }
    best.map(|(_, captured, targets)| (captured, targets))
}

pub fn read_json(path: &Path) -> Option<serde_json::Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw)
        .ok()
        .or_else(|| serde_json::from_str(&strip_jsonc(&raw)).ok())
}

pub fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        cleaned.push(chars[i]);
        i += 1;
    }
    cleaned
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}
