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
    let name = Extractor::type_name(node, extractor.source)?;
    let id = match parent {
        Some(owner) => extractor.member(&owner.id, name),
        None => extractor.declare(name, DeclKind::Type),
    };
    let line = node_line(node);
    extractor.add_node(&id, name, line, true, true);
    if let Some(declared) = extractor.node_mut(&id) {
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "type_path".to_owned(),
            serde_json::Value::String(name.to_owned()),
        );
        if is_extension(node) {
            metadata.insert("swift_extension".to_owned(), serde_json::Value::Bool(true));
        }
        if node.kind() == "protocol_declaration" {
            metadata.insert("swift_protocol".to_owned(), serde_json::Value::Bool(true));
        }
        declared.metadata = Some(metadata);
    }
    let container = parent
        .map(|owner| owner.id.clone())
        .unwrap_or_else(|| extractor.file_id.clone());
    extractor.add_edge(&container, &id, "contains", line, None);
    if !is_extension(node) {
        extractor.locals.insert(name.to_owned(), id.clone());
    }
    for base in bases(node, extractor.source) {
        let target = extractor
            .locals
            .get(base)
            .cloned()
            .unwrap_or_else(|| extractor.named(base));
        let relation = if protocol_label(extractor, base) {
            "implements"
        } else {
            "inherits"
        };
        extractor.add_edge(&id, &target, relation, line, None);
    }
    Some(Owner {
        id,
        name: name.to_owned(),
    })
}

pub fn declare_function<'t>(extractor: &mut Extractor<'t>, node: Node<'t>, owner: Option<&Owner>) {
    let name = function_name(node, extractor.source).unwrap_or("init");
    let id = match owner {
        Some(owner) => extractor.member(&owner.id, name),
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
        extractor
            .methods
            .insert((owner.name.clone(), name.to_owned()), id.clone());
    } else {
        let file_id = extractor.file_id.clone();
        extractor.add_edge(&file_id, &id, "contains", line, None);
        extractor.locals.insert(name.to_owned(), id.clone());
    }
    extractor
        .bodies
        .push(crate::swift::Body { caller: id, node });
}

pub fn declare_property(extractor: &mut Extractor<'_>, node: Node<'_>, owner: Option<&Owner>) {
    let Some(owner) = owner else {
        return;
    };
    let computed = children(node)
        .into_iter()
        .any(|child| child.kind() == "computed_property");
    if !computed {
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
    let id = extractor.member(&owner.id, name);
    let line = node_line(node);
    extractor.add_node(&id, &format!(".{name}"), line, true, false);
    extractor.add_edge(&owner.id, &id, "method", line, None);
    if let Some(type_name) = Extractor::type_name(node, extractor.source) {
        let target = extractor
            .locals
            .get(type_name)
            .cloned()
            .unwrap_or_else(|| extractor.named(type_name));
        extractor.add_edge(&id, &target, "references", line, Some("field"));
    }
}

pub fn declare_case(extractor: &mut Extractor<'_>, node: Node<'_>, owner: Option<&Owner>) {
    let Some(owner) = owner else {
        return;
    };
    let Some(name) = children(node)
        .into_iter()
        .find(|child| child.kind() == "simple_identifier")
        .map(|child| text(child, extractor.source))
    else {
        return;
    };
    let id = extractor.member(&owner.id, name);
    let line = node_line(node);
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
        id: id.clone(),
        label: name.to_owned(),
        source_file: extractor.path.to_owned(),
        source_location: Some(format!("L{line}")),
        node_type: Some("module".to_owned()),
        ..crate::schema::Node::default()
    });
    let file_id = extractor.file_id.clone();
    extractor.add_edge(&file_id, &id, "imports", line, Some("import"));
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

fn protocol_label(extractor: &Extractor<'_>, name: &str) -> bool {
    extractor.nodes.iter().any(|node| {
        node.label == name
            && node
                .metadata
                .as_ref()
                .is_some_and(|metadata| metadata.get("swift_protocol").is_some())
    })
}
