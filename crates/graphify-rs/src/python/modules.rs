// Ported from graphify/extractors/resolution.py:3725-3764 and graphify/extractors/resolution.py:3894-3966
// and graphify/extract.py:949-964

use std::path::{Path, PathBuf};

use crate::python::names::STDLIB_MODULES;

pub fn is_package_dir(directory: &Path) -> bool {
    directory.join("__init__.py").is_file() || directory.join("__init__.pyi").is_file()
}

pub fn probe(candidate: &Path) -> Option<PathBuf> {
    if candidate.is_dir() {
        for init in ["__init__.py", "__init__.pyi"] {
            let path = candidate.join(init);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    if candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    if candidate.as_os_str().is_empty() {
        return None;
    }
    for suffix in ["py", "pyi"] {
        let path = candidate.with_extension(suffix);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

pub fn resolve_module(
    module_name: &str,
    current: &Path,
    root: &Path,
    level: usize,
) -> Option<PathBuf> {
    if level > 0 {
        let mut base = current.parent()?.to_path_buf();
        for _ in 0..level.saturating_sub(1) {
            base = base.parent()?.to_path_buf();
        }
        let candidate = if module_name.is_empty() {
            base
        } else {
            base.join(module_name.replace('.', "/"))
        };
        return probe(&candidate);
    }
    let rel = module_name.replace('.', "/");
    let stdlib_shadow = module_name
        .split('.')
        .next()
        .is_some_and(|head| STDLIB_MODULES.contains(&head));
    let accept = |candidate: Option<PathBuf>| {
        candidate.filter(|path| {
            !stdlib_shadow
                || path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == "__init__.py" || name == "__init__.pyi")
        })
    };
    if let Some(hit) = accept(probe(&root.join(&rel))) {
        return Some(hit);
    }
    for ancestor in current.ancestors().skip(1) {
        if ancestor == root || !ancestor.starts_with(root) {
            break;
        }
        if is_package_dir(ancestor) {
            continue;
        }
        if let Some(hit) = accept(probe(&ancestor.join(&rel))) {
            return Some(hit);
        }
    }
    None
}

pub fn relative_to_root(path: &Path, root: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = relative
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect();
    Some(parts?.join("/"))
}

pub fn missing_relative_name(attempted: &Path, root: &Path, raw: &str) -> String {
    let Ok(relative) = attempted.strip_prefix(root) else {
        return format!("ref:{raw}");
    };
    let mut parts: Vec<&str> = relative
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .collect();
    if let Some(last) = parts.last_mut()
        && let Some(stem) = last
            .strip_suffix(".py")
            .or_else(|| last.strip_suffix(".pyi"))
    {
        *last = stem;
    }
    if parts.last() == Some(&"__init__") {
        parts.pop();
    }
    if parts.is_empty() {
        format!("ref:{raw}")
    } else {
        parts.join(".")
    }
}

pub fn under_type_checking(node: tree_sitter::Node, source: &str) -> bool {
    let mut child = node;
    for parent in crate::syntax::ancestors(node) {
        if matches!(parent.kind(), "if_statement" | "elif_clause")
            && parent.child_by_field_name("consequence") == Some(child)
            && condition_needs_type_checking(parent.child_by_field_name("condition"), source)
        {
            return true;
        }
        child = parent;
    }
    false
}

fn condition_needs_type_checking(condition: Option<tree_sitter::Node>, source: &str) -> bool {
    let Some(condition) = condition else {
        return false;
    };
    match condition.kind() {
        "identifier" => crate::syntax::text(condition, source) == "TYPE_CHECKING",
        "attribute" => {
            crate::syntax::field_text(condition, "attribute", source) == Some("TYPE_CHECKING")
        }
        "boolean_operator" | "binary_operator" => {
            let operator = condition
                .child_by_field_name("operator")
                .map(|node| crate::syntax::text(node, source))
                .unwrap_or_default();
            operator == "and"
                && (condition_needs_type_checking(condition.child_by_field_name("left"), source)
                    || condition_needs_type_checking(
                        condition.child_by_field_name("right"),
                        source,
                    ))
        }
        "parenthesized_expression" => {
            condition_needs_type_checking(condition.named_child(0), source)
        }
        _ => false,
    }
}
