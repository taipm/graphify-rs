// Ported from graphify/extract.py:1176-1310

use std::path::Path;

use tree_sitter::Node;

use crate::ids::{file_stem, make_id};
use crate::syntax::{children, line, text};
use crate::typescript::Extractor;

pub fn declare(extractor: &mut Extractor<'_>, node: Node<'_>) {
    if node.kind() == "export_statement" && !has_from(node, extractor.source) {
        return;
    }
    let Some(specifier) = module_specifier(node, extractor.source) else {
        return;
    };
    let line = line(node);
    let resolved = resolve(extractor.root, extractor.path, specifier);
    let target = resolved.as_ref().map_or_else(
        || make_id(&["ref", specifier]),
        |path| make_id(&[&file_stem(path)]),
    );
    let file_id = extractor.file_id.clone();
    extractor.add_edge(&file_id, &target, "imports_from", line, Some("import"));
    let Some(path) = resolved else {
        return;
    };
    let stem = file_stem(&path);
    for name in imported_names(node, extractor.source) {
        let symbol = make_id(&[&stem, &name]);
        extractor.add_edge(&file_id, &symbol, "imports", line, Some("import"));
        extractor.imported.insert(name, symbol);
    }
    if let Some(local) = default_import(node, extractor.source) {
        let exported = default_export_name(extractor.root, &path).unwrap_or_else(|| local.clone());
        let symbol = make_id(&[&stem, &exported]);
        extractor.add_edge(&file_id, &symbol, "imports", line, Some("import"));
        extractor.imported.insert(local, symbol);
    }
}

fn has_from(node: Node<'_>, source: &str) -> bool {
    children(node)
        .into_iter()
        .any(|child| child.kind() == "from" || text(child, source) == "from")
}

fn module_specifier<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    children(node).into_iter().find_map(|child| {
        (child.kind() == "string").then(|| text(child, source).trim_matches(['\'', '"', '`', ' ']))
    })
}

fn default_export_name(root: &Path, path: &str) -> Option<String> {
    let source = std::fs::read_to_string(root.join(path)).ok()?;
    let marker = "export default function ";
    let start = source.find(marker)? + marker.len();
    let name: String = source[start..]
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

fn default_import(node: Node<'_>, source: &str) -> Option<String> {
    for child in children(node) {
        if child.kind() == "import_clause" {
            for part in children(child) {
                if part.kind() == "identifier" {
                    return Some(text(part, source).to_owned());
                }
            }
        }
    }
    None
}

fn imported_names(node: Node<'_>, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    walk_names(node, source, &mut names);
    names
}

fn walk_names(node: Node<'_>, source: &str, names: &mut Vec<String>) {
    if node.kind() == "import_specifier" {
        if let Some(name) = node
            .child_by_field_name("name")
            .map(|child| text(child, source).to_owned())
        {
            names.push(name);
        }
        return;
    }
    for child in children(node) {
        walk_names(child, source, names);
    }
}

fn resolve(root: &Path, from: &str, specifier: &str) -> Option<String> {
    if !specifier.starts_with('.') {
        return alias(root, specifier);
    }
    let parent = Path::new(from).parent().unwrap_or(Path::new(""));
    let joined = parent.join(specifier);
    let stripped = specifier
        .strip_suffix(".js")
        .or_else(|| specifier.strip_suffix(".jsx"))
        .or_else(|| specifier.strip_suffix(".mjs"))
        .or_else(|| specifier.strip_suffix(".cjs"));
    let base = stripped.map_or(joined.clone(), |stem| parent.join(stem));
    let candidates = [
        joined.clone(),
        base.with_extension("ts"),
        base.with_extension("tsx"),
        base.with_extension("mts"),
        base.with_extension("cts"),
        joined.with_extension("ts"),
        joined.with_extension("tsx"),
        joined.join("index.ts"),
        joined.join("index.tsx"),
        base.join("index.ts"),
    ];
    for candidate in candidates {
        let absolute = root.join(&candidate);
        if absolute.is_file() {
            return Some(normalize(&posix(&candidate)));
        }
    }
    None
}

fn posix(path: &Path) -> String {
    path.components()
        .filter_map(|component| component.as_os_str().to_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn alias(root: &Path, specifier: &str) -> Option<String> {
    let config = root.join("tsconfig.json");
    let text = std::fs::read_to_string(config).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let options = value.get("compilerOptions")?;
    let base = options
        .get("baseUrl")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(".");
    let paths = options.get("paths")?.as_object()?;
    for (pattern, targets) in paths {
        let Some(star) = pattern.strip_suffix("/*") else {
            continue;
        };
        let Some(rest) = specifier
            .strip_prefix(star)
            .and_then(|tail| tail.strip_prefix('/'))
        else {
            continue;
        };
        let Some(target) = targets
            .as_array()
            .and_then(|items| items.first())
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let mapped = target.replace('*', rest);
        let joined = Path::new(base).join(mapped);
        for candidate in [
            joined.with_extension("ts"),
            joined.with_extension("tsx"),
            joined.clone(),
        ] {
            if root.join(&candidate).is_file() {
                return Some(normalize(&posix(&candidate)));
            }
        }
    }
    None
}

fn normalize(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}
