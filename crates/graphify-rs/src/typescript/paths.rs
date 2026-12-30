// Ported from graphify/extractors/resolution.py:72-125 and graphify/extractors/resolution.py:941-1004

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

type AliasTable = Vec<(String, Vec<String>)>;

const RESOLVE_EXTS: [&str; 8] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];
const INDEX_FILES: [&str; 6] = [
    "index.ts",
    "index.tsx",
    "index.js",
    "index.jsx",
    "index.mjs",
    "index.cts",
];

pub fn resolve_specifier(root: &Path, from_file: &str, raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let specifier = raw.split(['#', '?']).next().unwrap_or(raw);
    let start = root.join(from_file);
    let start_dir = start.parent().unwrap_or(root);
    if specifier.starts_with('.') {
        return relative_to_root(root, &resolve_import_path(&start_dir.join(specifier)));
    }
    if let Some(hit) = resolve_alias(root, start_dir, specifier) {
        return relative_to_root(root, &hit);
    }
    None
}

pub fn resolve_import_path(candidate: &Path) -> PathBuf {
    let candidate = normalize(candidate);
    if candidate.is_file() {
        return candidate;
    }
    if candidate.extension().and_then(|ext| ext.to_str()) == Some("js") {
        for replacement in ["ts", "tsx"] {
            let swapped = candidate.with_extension(replacement);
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
            let index_candidate = candidate.join(index);
            if index_candidate.is_file() {
                return index_candidate;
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

pub fn relative_to_root(root: &Path, path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let relative = path.strip_prefix(root).ok()?;
    let segments: Option<Vec<&str>> = relative
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect();
    Some(segments?.join("/"))
}

pub fn package_root(raw: &str) -> &str {
    if raw.starts_with('@') {
        let mut parts = raw.split('/');
        match (parts.next(), parts.next()) {
            (Some(scope), Some(name)) => {
                let end = scope.len() + 1 + name.len();
                raw.get(..end).unwrap_or(raw)
            }
            _ => raw,
        }
    } else {
        raw.split('/').next().unwrap_or(raw)
    }
}

fn resolve_alias(root: &Path, start_dir: &Path, raw: &str) -> Option<PathBuf> {
    let (aliases, base) = load_aliases(root, start_dir)?;
    let mapped = match_alias(raw, &aliases)?;
    let hit = resolve_import_path(&base.join(mapped));
    hit.is_file().then_some(hit)
}

fn match_alias(raw: &str, aliases: &[(String, Vec<String>)]) -> Option<String> {
    for (pattern, targets) in aliases {
        if let Some(mapped) = apply_pattern(pattern, raw, targets) {
            return Some(mapped);
        }
    }
    None
}

fn apply_pattern(pattern: &str, raw: &str, targets: &[String]) -> Option<String> {
    if let Some(prefix) = pattern.strip_suffix('*') {
        let rest = raw.strip_prefix(prefix)?;
        let target = targets.first()?;
        return Some(target.replace('*', rest));
    }
    (pattern == raw).then(|| targets.first().cloned()).flatten()
}

fn load_aliases(root: &Path, start_dir: &Path) -> Option<(AliasTable, PathBuf)> {
    let mut dir = start_dir.to_path_buf();
    loop {
        for name in ["tsconfig.json", "jsconfig.json"] {
            let config = dir.join(name);
            if config.is_file() {
                return read_aliases(&config);
            }
        }
        if dir == root || !dir.starts_with(root) {
            break;
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

pub fn read_aliases(config: &Path) -> Option<(AliasTable, PathBuf)> {
    let mut aliases = Vec::new();
    let mut seen = HashSet::new();
    collect_aliases(config, &mut aliases, &mut seen);
    let base = paths_base(config).unwrap_or_else(|| {
        config
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    });
    Some((aliases, base))
}

fn collect_aliases(
    config: &Path,
    aliases: &mut Vec<(String, Vec<String>)>,
    seen: &mut HashSet<PathBuf>,
) {
    let config = normalize(config);
    if !seen.insert(config.clone()) {
        return;
    }
    let Some(data) = read_json_config(&config) else {
        return;
    };
    if let Some(extends) = data.get("extends") {
        for parent in extends_list(extends) {
            if parent.starts_with('@') {
                continue;
            }
            if let Some(target) = local_extends_target(&config, &parent) {
                collect_aliases(&target, aliases, seen);
            }
        }
    }
    let Some(paths) = data
        .get("compilerOptions")
        .and_then(|opts| opts.get("paths"))
        .and_then(Value::as_object)
    else {
        return;
    };
    for (pattern, targets) in paths {
        let mapped: Vec<String> = targets
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if !mapped.is_empty() {
            aliases.retain(|(existing, _)| existing != pattern);
            aliases.push((pattern.clone(), mapped));
        }
    }
}

pub fn paths_base(config: &Path) -> Option<PathBuf> {
    let mut seen = HashSet::new();
    let mut current = normalize(config);
    while seen.insert(current.clone()) {
        let data = read_json_config(&current).unwrap_or(Value::Null);
        if let Some(base) = data
            .get("compilerOptions")
            .and_then(|opts| opts.get("baseUrl"))
            .and_then(Value::as_str)
            .filter(|base| !base.is_empty())
        {
            return current.parent().map(|parent| normalize(&parent.join(base)));
        }
        let Some(extends) = data.get("extends") else {
            return current.parent().map(Path::to_path_buf);
        };
        let next = extends_list(extends)
            .into_iter()
            .rev()
            .find_map(|item| local_extends_target(&current, &item));
        current = next?;
    }
    None
}

pub fn local_extends_target(config: &Path, reference: &str) -> Option<PathBuf> {
    if !(reference.starts_with("./")
        || reference.starts_with("../")
        || Path::new(reference).is_absolute())
    {
        return None;
    }
    let parent = config.parent().unwrap_or(Path::new("."));
    let candidate = normalize(&parent.join(reference));
    if candidate.is_file() {
        return Some(candidate);
    }
    if !reference.ends_with(".json") {
        let with_json =
            candidate.with_file_name(format!("{}.json", candidate.file_name()?.to_str()?));
        if with_json.is_file() {
            return Some(with_json);
        }
    }
    None
}

pub fn read_json_config(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw)
        .ok()
        .or_else(|| serde_json::from_str(&strip_jsonc(&raw)).ok())
}

pub fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            out.push(c);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\\' {
                    i += 1;
                    if i < chars.len() {
                        out.push(chars[i]);
                    }
                } else if chars[i] == '"' {
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = i.saturating_add(2);
            continue;
        }
        out.push(c);
        i += 1;
    }
    strip_trailing_commas(&out)
}

fn strip_trailing_commas(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' {
            out.push(chars[i]);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\\' {
                    i += 1;
                    if i < chars.len() {
                        out.push(chars[i]);
                    }
                } else if chars[i] == '"' {
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if chars[i] == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if matches!(chars.get(j), Some('}' | ']')) {
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn extends_list(value: &Value) -> Vec<String> {
    match value {
        Value::String(item) => vec![item.clone()],
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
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
