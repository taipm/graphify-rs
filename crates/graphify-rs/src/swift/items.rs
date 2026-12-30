// Ported from graphify/extract.py:1954-1980 and graphify/extractors/engine.py:12340-12640

use tree_sitter::Node;

use crate::ids::DeclKind;
use crate::swift::{Extractor, Owner, node_line};
use crate::syntax::{children, text};

pub fn declare_type<'t>(
    extractor: &mut Extractor<'t>,
    node: Node<'t>,
    parent: Option<&Owner>,
) -> Option<Owner> {
    let path = Extractor::type_path(node, extractor.source);
    let short = path
        .last()
        .copied()
        .or_else(|| Extractor::type_name(node, extractor.source))?;
    let qualified = path.join(".");
    let name = if is_extension(node) && !qualified.is_empty() {
        qualified.as_str()
    } else {
        short
    };
    if is_extension(node)
        && let Some(id) = extractor.paths.get(&qualified).cloned()
    {
        if let Some(declared) = extractor.node_mut(&id) {
            let metadata = declared.metadata.get_or_insert_with(serde_json::Map::new);
            metadata.insert("swift_extension".to_owned(), serde_json::Value::Bool(true));
            metadata.insert(
                "swift_extension_label".to_owned(),
                serde_json::Value::String(name.to_owned()),
            );
        }
        let line = node_line(node);
        let file_id = extractor.file_id.clone();
        extractor.add_edge(&file_id, &id, "contains", line, None);
        for base in bases(node, extractor.source) {
            let target = extractor
                .locals
                .get(base)
                .cloned()
                .unwrap_or_else(|| extractor.shared_stub(base));
            extractor.add_edge(&id, &target, "implements", line, None);
        }
        return Some(Owner {
            id,
            name: if qualified.is_empty() {
                short.to_owned()
            } else {
                qualified
            },
        });
    }
    let id = match parent {
        Some(owner) => extractor.member(&owner.id, name, DeclKind::Type),
        None => extractor.declare(name, DeclKind::Type),
    };
    let line = node_line(node);
    let type_path = match parent {
        Some(owner) => format!("{}.{}", owner.name, short),
        None if qualified.is_empty() => short.to_owned(),
        None => qualified.clone(),
    };
    extractor.add_node(&id, name, line, true, true);
    if let Some(declared) = extractor.node_mut(&id) {
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "type_path".to_owned(),
            serde_json::Value::String(type_path.clone()),
        );
        if is_extension(node) {
            metadata.insert("swift_extension".to_owned(), serde_json::Value::Bool(true));
            metadata.insert(
                "swift_extension_label".to_owned(),
                serde_json::Value::String(name.to_owned()),
            );
        }
        declared.metadata = Some(metadata);
    }
    let container = parent
        .map(|owner| owner.id.clone())
        .unwrap_or_else(|| extractor.file_id.clone());
    extractor.add_edge(&container, &id, "contains", line, None);
    if is_extension(node) {
        extractor
            .extensions
            .entry(name.to_owned())
            .or_insert_with(|| (id.clone(), line));
    } else {
        extractor.bind_local(name, &id);
        extractor.paths.insert(type_path.clone(), id.clone());
    }
    let mut first_base = true;
    for base in bases(node, extractor.source) {
        let target = extractor
            .locals
            .get(base)
            .cloned()
            .unwrap_or_else(|| extractor.shared_stub(base));
        let relation = classify_base(extractor, node, base, first_base);
        first_base = false;
        extractor.add_edge(&id, &target, relation, line, None);
    }
    Some(Owner {
        id,
        name: type_path,
    })
}

fn classify_base(
    extractor: &Extractor<'_>,
    node: Node<'_>,
    base: &str,
    first: bool,
) -> &'static str {
    if node.kind() == "protocol_declaration" {
        return "inherits";
    }
    if extractor.protocols.contains(base) {
        return "implements";
    }
    if extractor.classes.contains(base) {
        return "inherits";
    }
    let kind = declaration_kind(node);
    if matches!(kind, "struct" | "enum" | "extension" | "actor") {
        return "implements";
    }
    if first { "inherits" } else { "implements" }
}

fn declaration_kind(node: Node<'_>) -> &str {
    if children(node)
        .into_iter()
        .any(|child| child.kind() == "extension")
    {
        return "extension";
    }
    for child in children(node) {
        if matches!(child.kind(), "class" | "struct" | "enum" | "actor") {
            return child.kind();
        }
    }
    "class"
}

pub fn declare_function<'t>(extractor: &mut Extractor<'t>, node: Node<'t>, owner: Option<&Owner>) {
    let Some(name) = function_name(node, extractor.source) else {
        return;
    };
    let written = match owner {
        Some(owner) => crate::ids::make_id(&[&owner.id, name]),
        None => crate::ids::make_id(&[&extractor.stem, name]),
    };
    if extractor_has_foreign_node(extractor, &written, owner.is_some()) {
        if let Some(owner) = owner {
            let line = node_line(node);
            extractor.add_edge(&owner.id, &written, "method", line, None);
        }
        crate::swift::calls::type_refs(
            extractor,
            node,
            &written,
            owner.map(|owner| owner.id.as_str()),
        );
        crate::swift::types::record_parameters(extractor, node);
        extractor.bodies.push(crate::swift::Body {
            caller: written,
            node,
        });
        return;
    }
    let id = match owner {
        Some(owner) => extractor.member(&owner.id, name, DeclKind::Fn),
        None => extractor.declare(name, DeclKind::Fn),
    };
    let line = node_line(node);
    let label = if owner.is_some() {
        format!(".{name}()")
    } else {
        format!("{name}()")
    };
    extractor.add_node(&id, &label, line, true, false);
    if let Some(owner) = owner {
        extractor.add_edge(&owner.id, &id, "method", line, None);
    } else {
        let file_id = extractor.file_id.clone();
        extractor.add_edge(&file_id, &id, "contains", line, None);
        extractor.bind_local(name, &id);
    }
    crate::swift::calls::type_refs(extractor, node, &id, owner.map(|owner| owner.id.as_str()));
    crate::swift::types::record_parameters(extractor, node);
    extractor
        .bodies
        .push(crate::swift::Body { caller: id, node });
}

pub fn declare_property<'t>(extractor: &mut Extractor<'t>, node: Node<'t>, owner: Option<&Owner>) {
    let Some(owner) = owner else {
        return;
    };
    let line = node_line(node);
    let generics = crate::swift::calls::generic_names(node, extractor.source);
    for (type_name, generic) in crate::swift::calls::field_refs(node, extractor.source) {
        if generics.contains(&type_name) {
            continue;
        }
        let target = extractor
            .locals
            .get(type_name)
            .cloned()
            .or_else(|| {
                extractor
                    .extensions
                    .get(type_name)
                    .and_then(|(id, declared)| (line >= *declared).then(|| id.clone()))
            })
            .unwrap_or_else(|| extractor.named(type_name));
        if target != owner.id {
            extractor.add_edge(
                &owner.id,
                &target,
                "references",
                line,
                Some(if generic { "generic_arg" } else { "field" }),
            );
        }
    }
    crate::swift::types::record_property(extractor, node);
    let computed = children(node)
        .into_iter()
        .any(|child| child.kind() == "computed_property");
    if !computed {
        extractor.initializers.push((owner.id.clone(), node));
        return;
    }
    let Some(name) = children(node).into_iter().find_map(|child| {
        (child.kind() == "pattern").then(|| {
            children(child)
                .into_iter()
                .find(|item| item.kind() == "simple_identifier")
                .map(|item| text(item, extractor.source))
        })?
    }) else {
        return;
    };
    let written = crate::ids::make_id(&[&owner.id, name]);
    if extractor_has_foreign_node(extractor, &written, true) {
        let line = node_line(node);
        extractor.add_edge(&owner.id, &written, "method", line, None);
        return;
    }
    let id = extractor.member(&owner.id, name, DeclKind::Var);
    let line = node_line(node);
    extractor.add_node(&id, &format!(".{name}"), line, true, false);
    extractor.add_edge(&owner.id, &id, "method", line, None);
    extractor
        .bodies
        .push(crate::swift::Body { caller: id, node });
}

pub fn declare_case(extractor: &mut Extractor<'_>, node: Node<'_>, owner: Option<&Owner>) {
    let Some(owner) = owner else {
        return;
    };
    let line = node_line(node);
    for child in children(node) {
        if child.kind() != "simple_identifier" {
            continue;
        }
        declare_one_case(extractor, owner, text(child, extractor.source), line);
    }
    for child in children(node) {
        if child.kind() != "enum_type_parameters" {
            continue;
        }
        let generics = crate::swift::calls::generic_names(node, extractor.source);
        for (name, generic) in crate::swift::calls::field_refs_from(child, extractor.source) {
            if generics.contains(&name) {
                continue;
            }
            let target = extractor
                .locals
                .get(name)
                .cloned()
                .unwrap_or_else(|| extractor.named(name));
            if target != owner.id {
                extractor.add_edge(
                    &owner.id,
                    &target,
                    "references",
                    line,
                    Some(if generic { "generic_arg" } else { "type" }),
                );
            }
        }
    }
}

fn declare_one_case(extractor: &mut Extractor<'_>, owner: &Owner, name: &str, line: usize) {
    let id = extractor.member(&owner.id, name, DeclKind::Var);
    extractor.add_node(&id, name, line, false, false);
    extractor.add_edge(&owner.id, &id, "case_of", line, None);
}

pub fn declare_import(extractor: &mut Extractor<'_>, node: Node<'_>) {
    let Some(name) = children(node).into_iter().find_map(|child| {
        if child.kind() == "identifier" {
            Some(text(child, extractor.source))
        } else {
            Extractor::type_name(child, extractor.source)
        }
    }) else {
        return;
    };
    let id = crate::ids::make_id(&[name]);
    let line = node_line(node);
    extractor.insert(crate::schema::Node {
        id: id.as_str().into(),
        label: name.into(),
        source_file: extractor.path.into(),
        source_location: Some(format!("L{line}")),
        node_type: Some("module".to_owned()),
        ..crate::schema::Node::default()
    });
    let file_id = extractor.file_id.clone();
    extractor.add_edge(&file_id, id.as_str(), "imports", line, Some("import"));
}

fn extractor_has_foreign_node(extractor: &Extractor<'_>, id: &str, member: bool) -> bool {
    if !member {
        return false;
    }
    extractor.nodes.iter().any(|node| {
        node.id.as_ref() == id && !node.label.starts_with('.') && !node.label.ends_with("()")
    })
}

fn function_name<'t>(node: Node<'t>, source: &'t str) -> Option<&'t str> {
    if node.kind() == "init_declaration" {
        return Some("init");
    }
    if node.kind() == "deinit_declaration" {
        return Some("deinit");
    }
    if node.kind() == "subscript_declaration" {
        return Some("subscript");
    }
    children(node)
        .into_iter()
        .find(|child| child.kind() == "simple_identifier")
        .map(|child| text(child, source))
}

fn is_extension(node: Node<'_>) -> bool {
    children(node)
        .into_iter()
        .any(|child| child.kind() == "extension")
}

fn bases<'t>(node: Node<'t>, source: &'t str) -> Vec<&'t str> {
    children(node)
        .into_iter()
        .filter(|child| child.kind() == "inheritance_specifier")
        .filter_map(|child| Extractor::type_name(child, source))
        .collect()
}
