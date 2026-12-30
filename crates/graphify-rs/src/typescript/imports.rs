// Ported from graphify/extract.py:1176-1310

use tree_sitter::Node;

use crate::ids::{file_stem, make_id};
use crate::schema::Edge;
use crate::syntax::{children, line, text};
use crate::typescript::Extractor;
use crate::typescript::paths::{external_id, resolve_specifier};

pub fn extract(file: &mut Extractor, node: Node) {
    let is_reexport = node.kind() == "export_statement";
    if is_reexport && !has_from(node, file.source) {
        return;
    }
    let type_only = children(node)
        .into_iter()
        .any(|child| child.kind() == "type" && !child.is_named());
    let Some(raw) = module_string(node, file.source) else {
        return;
    };
    let line = line(node);
    let resolved = resolve_specifier(file.root, file.path, &raw);
    let target_id = resolved
        .as_deref()
        .map(|path| make_id(&[&file_stem(path)]))
        .unwrap_or_else(|| external_id(&raw));
    if is_reexport {
        file.edges.push(import_edge(
            &file.file_id,
            &target_id,
            "imports_from",
            file.path,
            line,
            "re-export",
            type_only,
        ));
    }
    file.edges.push(import_edge(
        &file.file_id,
        &target_id,
        if is_reexport {
            "re_exports"
        } else {
            "imports_from"
        },
        file.path,
        line,
        if is_reexport { "export" } else { "import" },
        type_only,
    ));
    let Some(target_path) = resolved else {
        return;
    };
    let target_stem = file_stem(&target_path);
    if is_reexport {
        named_reexports(file, node, &target_stem, line, type_only);
        if is_star(node) {
            // file-level re_exports already emitted
        }
    } else {
        named_imports(file, node, &target_stem, line, type_only);
    }
}

fn named_imports(
    file: &mut Extractor,
    node: Node,
    target_stem: &str,
    line: usize,
    type_only: bool,
) {
    for child in children(node) {
        if child.kind() != "import_clause" {
            continue;
        }
        for sub in children(child) {
            if sub.kind() != "named_imports" {
                continue;
            }
            for spec in children(sub) {
                if spec.kind() != "import_specifier" {
                    continue;
                }
                let Some(name) = spec.child_by_field_name("name") else {
                    continue;
                };
                let sym = text(name, file.source);
                if let Some(alias) = spec.child_by_field_name("alias") {
                    file.import_aliases
                        .insert(text(alias, file.source).to_owned(), sym.to_owned());
                }
                file.edges.push(import_edge(
                    &file.file_id,
                    &make_id(&[target_stem, sym]),
                    "imports",
                    file.path,
                    line,
                    "import",
                    type_only,
                ));
            }
        }
    }
}

fn named_reexports(
    file: &mut Extractor,
    node: Node,
    target_stem: &str,
    line: usize,
    type_only: bool,
) {
    for child in children(node) {
        if child.kind() != "export_clause" {
            continue;
        }
        for spec in children(child) {
            if spec.kind() != "export_specifier" {
                continue;
            }
            let Some(name) = spec.child_by_field_name("name") else {
                continue;
            };
            let sym = text(name, file.source);
            if sym == "default" {
                continue;
            }
            let exported = spec
                .child_by_field_name("alias")
                .map(|alias| text(alias, file.source))
                .unwrap_or(sym);
            file.edges.push(import_edge(
                &file.file_id,
                &make_id(&[target_stem, exported]),
                "re_exports",
                file.path,
                line,
                "re-export",
                type_only,
            ));
        }
    }
}

fn import_edge(
    source: &str,
    target: &str,
    relation: &str,
    path: &str,
    line: usize,
    context: &str,
    type_only: bool,
) -> Edge {
    Edge {
        source: source.to_owned(),
        target: target.to_owned(),
        relation: relation.to_owned(),
        context: Some(context.to_owned()),
        type_only,
        source_file: path.to_owned(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        ..Edge::default()
    }
}

fn has_from(node: Node, source: &str) -> bool {
    children(node)
        .into_iter()
        .any(|child| child.kind() == "from" || text(child, source) == "from")
}

fn is_star(node: Node) -> bool {
    children(node).into_iter().any(|child| child.kind() == "*")
}

fn module_string(node: Node, source: &str) -> Option<String> {
    for child in children(node) {
        if child.kind() == "string" {
            return Some(unquote(text(child, source)));
        }
        if child.kind() == "import_require_clause" {
            return children(child)
                .into_iter()
                .find(|sub| sub.kind() == "string")
                .map(|sub| unquote(text(sub, source)));
        }
    }
    None
}

fn unquote(raw: &str) -> String {
    raw.trim_matches(|c| c == '\'' || c == '"' || c == '`' || c == ' ')
        .to_owned()
}
