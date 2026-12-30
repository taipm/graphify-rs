// Ported from graphify/extractors/blood_ts.py:342-494

use tree_sitter::Node;

use crate::blood::Extract;
use crate::blood::names::{simple_type_name, test_name};
use crate::blood::syntax::{children, named_children, text};
use crate::blood::syntax::{
    find_body_block, kw_line, last_name_end, name_field, ns_segments, recovered_before_keyword,
};
use crate::ids::make_id;
use crate::syntax::starts_uppercase;

const TYPE_DECLS: [&str; 6] = [
    "struct_item",
    "enum_item",
    "trait_item",
    "service_item",
    "layer_item",
    "bundle_item",
];
const METHOD_CONTAINERS: [&str; 4] = ["trait_item", "service_item", "layer_item", "bundle_item"];

pub fn module_nid(extract: &Extract<'_, '_>, root: Node) -> String {
    let source = extract.source;
    for child in named_children(root) {
        if child.kind() == "namespace_item" {
            if !source.as_bytes()[..child.start_byte()].contains(&b'{') {
                let name = ns_segments(child, source).join(".");
                return make_id(&[&extract.stem, "namespace", &name]);
            }
            break;
        }
    }
    extract.file_id.clone()
}

pub fn walk<'a, 't>(
    extract: &mut Extract<'a, 't>,
    items: &[Node<'t>],
    container_nid: &str,
    in_type: bool,
) {
    for item in items {
        let keyword = match item.kind() {
            "fn_item" => "fn",
            "struct_item" => "struct",
            "enum_item" => "enum",
            "trait_item" => "trait",
            "service_item" => "service",
            "layer_item" => "layer",
            "bundle_item" => "bundle",
            "impl_item" => "impl",
            "const_item" => "const",
            "type_item" => "type",
            "namespace_item" => "namespace",
            "test_item" => {
                if children(*item)
                    .first()
                    .is_some_and(|child| text(*child, extract.source) == "prop")
                {
                    "prop"
                } else {
                    "test"
                }
            }
            _ => "",
        };
        if !keyword.is_empty() && recovered_before_keyword(*item, keyword, extract.source) {
            continue;
        }
        if item.kind() == "test_item" && hyphenated_test(*item, extract.source) {
            continue;
        }
        match item.kind() {
            "namespace_item" => namespace(extract, *item),
            "fn_item" => function(extract, *item, container_nid, in_type),
            kind if TYPE_DECLS.contains(&kind) => type_decl(extract, *item, container_nid),
            "impl_item" => impl_item(extract, *item),
            "const_item" | "type_item" => const_or_alias(extract, *item, container_nid),
            "test_item" => test_item(extract, *item),
            _ => {}
        }
    }
}

fn namespace(extract: &mut Extract<'_, '_>, item: Node) {
    let name = ns_segments(item, extract.source).join(".");
    let nid = make_id(&[&extract.stem, "namespace", &name]);
    let line = kw_line(item, "namespace", extract.source);
    extract.add_node(&nid, &name, line);
    extract.add_edge(&extract.file_id.clone(), &nid, "contains", line, None);
}

fn function<'a, 't>(
    extract: &mut Extract<'a, 't>,
    item: Node<'t>,
    container_nid: &str,
    in_type: bool,
) {
    let parts = name_field(item, extract.source);
    let Some(name) = parts.last().cloned() else {
        return;
    };
    let owner = parts
        .iter()
        .rev()
        .nth(1)
        .filter(|part| starts_uppercase(part))
        .cloned();
    let line = kw_line(item, "fn", extract.source);
    let body = find_body_block(item);
    let nid = if in_type {
        let nid = make_id(&[container_nid, &name]);
        extract.add_node(&nid, &format!(".{name}()"), line);
        extract.add_edge(container_nid, &nid, "method", line, None);
        nid
    } else if let Some(owner) = owner {
        let owner_nid = make_id(&[&extract.stem, &owner]);
        extract.add_node(&owner_nid, &owner, line);
        extract.reg_type(&owner, &owner_nid);
        let nid = make_id(&[&owner_nid, &name]);
        extract.add_node(&nid, &format!(".{name}()"), line);
        extract.add_edge(&owner_nid, &nid, "method", line, None);
        nid
    } else {
        let nid = make_id(&[&extract.stem, &name]);
        extract.add_node(&nid, &format!("{name}()"), line);
        extract.add_edge(container_nid, &nid, "contains", line, None);
        extract.add_free_fn(&name, &nid);
        nid
    };
    let start = last_name_end(item);
    let end = body.map_or(item.end_byte(), |body| body.start_byte());
    if let Some(region) = extract.source.get(start..end) {
        extract
            .type_refs
            .push((nid.clone(), region.to_owned(), line, "signature_type"));
    }
    if let Some(body) = body {
        extract.bodies.push((nid, body));
    }
}

fn type_decl<'a, 't>(extract: &mut Extract<'a, 't>, item: Node<'t>, container_nid: &str) {
    let parts = name_field(item, extract.source);
    let Some(name) = parts.last().cloned() else {
        return;
    };
    let keyword = item.kind().strip_suffix("_item").unwrap_or(item.kind());
    let line = kw_line(item, keyword, extract.source);
    let nid = make_id(&[&extract.stem, &name]);
    extract.add_node(&nid, &name, line);
    extract.add_edge(container_nid, &nid, "contains", line, None);
    extract.reg_type(&name, &nid);
    if item.kind() == "enum_item" {
        variants(extract, item, &nid);
    }
    if METHOD_CONTAINERS.contains(&item.kind()) {
        let methods: Vec<Node> = children(item)
            .into_iter()
            .filter(|child| child.kind() == "fn_item")
            .collect();
        walk(extract, &methods, &nid, true);
    }
    if item.kind() == "struct_item" || item.kind() == "enum_item" {
        let start = last_name_end(item);
        if let Some(region) = extract.source.get(start..item.end_byte()) {
            extract
                .type_refs
                .push((nid, region.to_owned(), line, "field_type"));
        }
    }
}

fn variants(extract: &mut Extract<'_, '_>, item: Node, enum_nid: &str) {
    for variant in children(item) {
        if variant.kind() != "variant" {
            continue;
        }
        let parts = name_field(variant, extract.source);
        let Some(name) = parts.first() else {
            continue;
        };
        let line = variant.start_position().row + 1;
        let nid = make_id(&[enum_nid, name]);
        extract.add_node(&nid, name, line);
        extract.add_edge(enum_nid, &nid, "case_of", line, None);
    }
}

fn impl_item<'a, 't>(extract: &mut Extract<'a, 't>, item: Node<'t>) {
    let Some(type_node) = item.child_by_field_name("type") else {
        return;
    };
    let type_name = simple_type_name(text(type_node, extract.source));
    if type_name.is_empty() {
        return;
    }
    let line = kw_line(item, "impl", extract.source);
    let type_nid = make_id(&[&extract.stem, &type_name]);
    extract.add_node(&type_nid, &type_name, line);
    extract.reg_type(&type_name, &type_nid);
    if let Some(trait_node) = item.child_by_field_name("trait") {
        let trait_name = simple_type_name(text(trait_node, extract.source));
        if !trait_name.is_empty() {
            let same = make_id(&[&extract.stem, &trait_name]);
            let trait_nid = if extract.seen.contains(&same) {
                same
            } else {
                make_id(&[&trait_name])
            };
            if !extract.seen.contains(&trait_nid) {
                extract.add_node(&trait_nid, &trait_name, line);
            }
            extract.add_edge(&type_nid, &trait_nid, "implements", line, Some("impl"));
        }
    }
    let methods: Vec<Node> = children(item)
        .into_iter()
        .filter(|child| child.kind() == "fn_item")
        .collect();
    walk(extract, &methods, &type_nid, true);
}

fn const_or_alias(extract: &mut Extract<'_, '_>, item: Node, container_nid: &str) {
    let parts = name_field(item, extract.source);
    let Some(name) = parts.first().cloned() else {
        return;
    };
    let keyword = if item.kind() == "const_item" {
        "const"
    } else {
        "type"
    };
    let line = kw_line(item, keyword, extract.source);
    let nid = make_id(&[&extract.stem, &name]);
    extract.add_node(&nid, &name, line);
    extract.add_edge(container_nid, &nid, "contains", line, None);
    if item.kind() == "type_item" {
        extract.reg_type(&name, &nid);
    }
}

fn test_item<'a, 't>(extract: &mut Extract<'a, 't>, item: Node<'t>) {
    let keyword = children(item)
        .first()
        .map(|child| text(*child, extract.source))
        .filter(|kw| *kw == "test" || *kw == "prop")
        .unwrap_or("test");
    let tname = item
        .child_by_field_name("name")
        .map(|node| test_name(text(node, extract.source)))
        .unwrap_or_default();
    let line = kw_line(item, keyword, extract.source);
    let suffix = if tname.is_empty() {
        line.to_string()
    } else {
        tname.clone()
    };
    let nid = make_id(&[&extract.stem, keyword, &suffix]);
    extract.add_node(&nid, &format!("{keyword} \"{tname}\""), line);
    extract.add_edge(&extract.module_nid.clone(), &nid, "contains", line, None);
    if let Some(body) = find_body_block(item) {
        extract.bodies.push((nid, body));
    }
}

fn hyphenated_test(item: Node, source: &str) -> bool {
    let kids = children(item);
    let Some(keyword) = kids.first() else {
        return false;
    };
    source
        .get(keyword.end_byte()..)
        .is_some_and(|rest| rest.starts_with('-'))
}
