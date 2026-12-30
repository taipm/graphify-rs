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
        .map(|path| import_target(file, path))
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
    } else {
        named_imports(
            file,
            node,
            &target_stem,
            line,
            type_only,
            Some(target_path.as_str()),
        );
    }
}

fn named_imports(
    file: &mut Extractor,
    node: Node,
    target_stem: &str,
    line: usize,
    type_only: bool,
    resolved: Option<&str>,
) {
    for child in children(node) {
        if child.kind() != "import_clause" {
            continue;
        }
        for sub in children(child) {
            if sub.kind() == "identifier" {
                let local = text(sub, file.source);
                let exported = default_export_name(file, target_stem);
                file.free
                    .entry(local.to_owned())
                    .or_insert_with(|| make_id(&[target_stem, &exported]));
                continue;
            }
            if sub.kind() == "namespace_import"
                && let Some(target_path) = resolved
            {
                let mut names = sub.walk();
                for name in sub.named_children(&mut names) {
                    if name.kind() == "identifier" {
                        crate::resolve::ts_members::remember_namespace(
                            file.path,
                            text(name, file.source),
                            target_path,
                        );
                    }
                }
                continue;
            }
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
                let local = spec
                    .child_by_field_name("alias")
                    .map(|alias| text(alias, file.source))
                    .unwrap_or(sym);
                if local != sym {
                    file.import_aliases.insert(local.to_owned(), sym.to_owned());
                }
                file.free
                    .entry(local.to_owned())
                    .or_insert_with(|| make_id(&[target_stem, sym]));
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

fn import_target(file: &mut Extractor, path: &str) -> String {
    if path.ends_with(".css") {
        let id = format!("ref:stylesheet:{path}");
        file.insert_node(crate::schema::Node {
            id: id.clone().into(),
            label: id.clone().into(),
            file_type: crate::schema::FileType::Concept,
            node_type: Some("external".to_owned()),
            external: true,
            ..crate::schema::Node::default()
        });
        return id;
    }
    make_id(&[&file_stem(path)])
}

fn default_export_name(file: &Extractor, target_stem: &str) -> String {
    for extension in ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs"] {
        let candidate = format!("{target_stem}.{extension}");
        let Ok(source) = std::fs::read_to_string(file.root.join(&candidate)) else {
            continue;
        };
        if let Some(name) = exported_default(&candidate, &source) {
            return name;
        }
    }
    "default".to_owned()
}

fn exported_default(path: &str, source: &str) -> Option<String> {
    let mut parser = tree_sitter::Parser::new();
    let grammar = if path.ends_with(".ts") || path.ends_with(".mts") || path.ends_with(".cts") {
        crate::grammars::Grammar::TypeScript
    } else {
        crate::grammars::Grammar::Tsx
    };
    parser.set_language(&grammar.into()).ok()?;
    let tree = parser.parse(source, None)?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() != "export_statement" {
            continue;
        }
        let mut inner = child.walk();
        if !child
            .children(&mut inner)
            .any(|node| node.kind() == "default")
        {
            continue;
        }
        if let Some(declaration) = child.child_by_field_name("declaration")
            && let Some(name) = declaration.child_by_field_name("name")
        {
            return Some(text(name, source).to_owned());
        }
    }
    None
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
        source: source.to_owned().into(),
        target: target.to_owned().into(),
        relation: relation.to_owned().into(),
        context: Some(context.to_owned()),
        type_only,
        source_file: path.to_owned().into(),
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
