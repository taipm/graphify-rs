// Ported from graphify/extractors/rust.py:680-1023

use std::collections::HashSet;
use std::rc::Rc;

use tree_sitter::Node;

use crate::ids::make_id;
use crate::rust::census::is_type_item;
use crate::rust::syntax::{child_of_kind, children, field_text, last_segment, line, text};
use crate::rust::types::{
    Role, collect_type_refs, names_the_trait, return_type, simple_generic_impl_key,
    type_params_in_scope,
};
use crate::rust::{Body, Extractor, Implementor, Owner};

struct Members<'t> {
    parent: Node<'t>,
    owner: Option<Rc<Owner<'t>>>,
}

impl<'t> Extractor<'t> {
    pub(super) fn walk(&mut self, root: Node<'t>) {
        let mut stack = vec![(root, None)];
        while let Some((node, owner)) = stack.pop() {
            let members = match node.kind() {
                "function_item" | "function_signature_item" => {
                    self.function(node, owner);
                    None
                }
                "macro_definition" => {
                    self.macro_definition(node);
                    None
                }
                "static_item" | "const_item" => {
                    self.constant(node, owner.as_deref());
                    None
                }
                "use_declaration" => {
                    self.use_declaration(node);
                    None
                }
                "impl_item" => self.implementation(node),
                "type_item" if is_associated_type(node) => None,
                kind if is_type_item(kind) => self.type_declaration(node),
                _ => Some(Members {
                    parent: node,
                    owner: None,
                }),
            };
            if let Some(Members { parent, owner }) = members {
                let nested = children(parent).into_iter().rev();
                stack.extend(nested.map(|child| (child, owner.clone())));
            }
        }
    }

    fn function(&mut self, node: Node<'t>, owner: Option<Rc<Owner<'t>>>) {
        let Some(name) = field_text(node, "name", self.source) else {
            return;
        };
        let line = line(node);
        let self_type = owner.as_deref().and_then(Owner::self_type);
        let method_key = self_type.map(|self_type| (last_segment(self_type), name));
        let id = if let Some(owner) = owner.as_deref() {
            let id = self.member_id(owner, name);
            self.add_node(&id, &format!(".{name}()"), line);
            self.add_edge(&owner.id, &id, "method", line);
            id
        } else {
            let id = self.file_item_id(name);
            self.add_node(&id, &format!("{name}()"), line);
            self.contain(&id, line);
            id
        };
        if let Some(key) = method_key.clone()
            && node.kind() == "function_item"
        {
            self.methods.entry(key).or_default().insert(id.clone());
        }
        if let Some(returned) = return_type(node, self.source, self_type) {
            if let Some(key) = method_key {
                let returns = self.method_returns.entry(key).or_default();
                returns.insert(returned.clone());
            } else if owner.is_none() {
                let returns = self.function_returns.entry(name).or_default();
                returns.insert(returned.clone());
            }
            if let Some(function) = self.node_mut(&id) {
                function.rust_ret = Some(returned);
            }
        }
        self.signature_types(node, &id, line);
        if let Some(block) = node.child_by_field_name("body") {
            self.bodies.push(Body {
                caller: id,
                block,
                owner,
            });
        }
    }

    fn signature_types(&mut self, function: Node<'t>, id: &str, line: usize) {
        let type_params = type_params_in_scope(function, self.source);
        let parameters = function.child_by_field_name("parameters").map(children);
        for parameter in parameters.unwrap_or_default() {
            if parameter.kind() == "parameter" {
                let declared = parameter.child_by_field_name("type");
                self.reference_types(id, declared, "parameter_type", line, &type_params);
            }
        }
        let returned = function.child_by_field_name("return_type");
        self.reference_types(id, returned, "return_type", line, &type_params);
    }

    fn reference_types(
        &mut self,
        id: &str,
        type_node: Option<Node<'t>>,
        context: &str,
        line: usize,
        type_params: &HashSet<&str>,
    ) {
        let Some(type_node) = type_node else {
            return;
        };
        let local_types = &self.census.referable_types;
        for type_ref in collect_type_refs(type_node, self.source, local_types, type_params) {
            let context = match type_ref.role {
                Role::GenericArgument => "generic_arg",
                Role::Type => context,
            };
            self.reference(id, type_ref.name, "references", Some(context), line);
        }
    }

    fn reference_trait(
        &mut self,
        id: &str,
        bound: Node<'t>,
        relation: &str,
        line: usize,
        type_params: &HashSet<&str>,
    ) {
        let local_types = &self.census.referable_types;
        let refs = collect_type_refs(bound, self.source, local_types, type_params);
        for (index, type_ref) in refs.into_iter().enumerate() {
            if names_the_trait(bound, index, type_ref.role) {
                self.reference(id, type_ref.name, relation, None, line);
            } else {
                let context = Some("generic_arg");
                self.reference(id, type_ref.name, "references", context, line);
            }
        }
    }

    fn reference(
        &mut self,
        id: &str,
        name: &str,
        relation: &str,
        context: Option<&str>,
        line: usize,
    ) {
        let target = self.named_type(name);
        if target != id {
            let mut edge = self.edge(id, &target, relation, line);
            edge.context = context.map(str::to_owned);
            self.edges.push(edge);
        }
    }

    fn contain(&mut self, id: &str, line: usize) {
        self.edges
            .push(self.edge(&self.file_id, id, "contains", line));
    }

    fn macro_definition(&mut self, node: Node<'t>) {
        let Some(name) = field_text(node, "name", self.source) else {
            return;
        };
        let line = line(node);
        let id = make_id(&[&self.stem, "macro", name]);
        self.add_node(&id, &format!("{name}!"), line);
        self.contain(&id, line);
        self.macros.entry(name).or_insert(id);
    }

    fn constant(&mut self, node: Node<'t>, owner: Option<&Owner<'t>>) {
        let Some(name) = field_text(node, "name", self.source).filter(|name| *name != "_") else {
            return;
        };
        let line = line(node);
        let id = if let Some(owner) = owner {
            let id = self.member_id(owner, name);
            self.add_node(&id, &format!(".{name}"), line);
            self.add_edge(&owner.id, &id, "contains", line);
            id
        } else {
            let id = self.file_item_id(name);
            self.add_node(&id, name, line);
            self.contain(&id, line);
            id
        };
        let type_params = type_params_in_scope(node, self.source);
        let declared = node.child_by_field_name("type");
        self.reference_types(&id, declared, "field", line, &type_params);
    }

    fn type_declaration(&mut self, node: Node<'t>) -> Option<Members<'t>> {
        let name = field_text(node, "name", self.source)?;
        let line = line(node);
        let id = self.file_item_id(name);
        self.add_node(&id, name, line);
        if let Some(declaration) = self.node_mut(&id) {
            *declaration.rust_declaration_count.get_or_insert(0) += 1;
        }
        self.contain(&id, line);
        let type_params = type_params_in_scope(node, self.source);
        match node.kind() {
            "struct_item" | "union_item" => {
                for list in children(node) {
                    self.fields(&id, list, &type_params);
                }
            }
            "enum_item" => self.variants(&id, node, &type_params),
            "trait_item" => {
                let bounds = child_of_kind(node, "trait_bounds").map(children);
                for bound in bounds.unwrap_or_default() {
                    if bound.is_named() {
                        self.reference_trait(&id, bound, "inherits", line, &type_params);
                    }
                }
                let owner = Owner {
                    id,
                    implementor: None,
                };
                return Some(Members {
                    parent: node.child_by_field_name("body")?,
                    owner: Some(Rc::new(owner)),
                });
            }
            _ => {}
        }
        None
    }

    fn fields(&mut self, id: &str, list: Node<'t>, type_params: &HashSet<&str>) {
        match list.kind() {
            "field_declaration_list" => {
                for field in children(list) {
                    if field.kind() == "field_declaration" {
                        let declared = field.child_by_field_name("type");
                        self.reference_types(id, declared, "field", line(field), type_params);
                    }
                }
            }
            "ordered_field_declaration_list" => {
                let line = match list.parent() {
                    Some(variant) if variant.kind() == "enum_variant" => line(variant),
                    _ => line(list),
                };
                for declared in children(list).into_iter().filter(is_tuple_field_type) {
                    self.reference_types(id, Some(declared), "field", line, type_params);
                }
            }
            _ => {}
        }
    }

    fn variants(&mut self, id: &str, node: Node<'t>, type_params: &HashSet<&str>) {
        let variants = child_of_kind(node, "enum_variant_list").map(children);
        for variant in variants.unwrap_or_default() {
            if variant.kind() != "enum_variant" {
                continue;
            }
            if let Some(name) = field_text(variant, "name", self.source) {
                let variant_id = make_id(&[id, name]);
                self.add_node(&variant_id, name, line(variant));
                self.add_edge(id, &variant_id, "case_of", line(variant));
            }
            for list in children(variant) {
                self.fields(id, list, type_params);
            }
        }
    }

    fn implementation(&mut self, node: Node<'t>) -> Option<Members<'t>> {
        let body = node.child_by_field_name("body");
        let Some(implementor) = node.child_by_field_name("type") else {
            return body.map(|parent| Members {
                parent,
                owner: None,
            });
        };
        let line = line(node);
        let written = text(implementor, self.source).trim();
        let written_id = make_id(&[&self.stem, written]);
        let name = self.census.impl_name(node, written);
        let id = self.item_id(&written_id, name);
        self.add_node(&id, written, line);
        if let Some(bound) = node.child_by_field_name("trait") {
            let type_params = type_params_in_scope(node, self.source);
            self.reference_trait(&id, bound, "implements", line, &type_params);
        }

        let parent = body?;
        let impl_key = simple_generic_impl_key(node, self.source);
        let has_methods = children(parent)
            .iter()
            .any(|member| matches!(member.kind(), "function_item" | "function_signature_item"));
        if has_methods {
            self.record_impl_key(&id, impl_key.as_deref());
        }
        let self_type = written.split('<').next().map(str::trim);
        let owner = Owner {
            id,
            implementor: Some(Implementor {
                self_type: self_type.filter(|name| !name.is_empty()),
                impl_key,
                written_id,
            }),
        };
        Some(Members {
            parent,
            owner: Some(Rc::new(owner)),
        })
    }

    fn record_impl_key(&mut self, id: &str, impl_key: Option<&str>) {
        let agreed = self
            .impl_keys
            .entry(id.to_owned())
            .or_insert_with(|| impl_key.map(str::to_owned));
        if agreed.as_deref() != impl_key {
            *agreed = None;
        }
        let agreed = agreed.clone();
        if let Some(implementor) = self.node_mut(id) {
            implementor.rust_impl_key = agreed;
        }
    }
}

fn is_associated_type(node: Node) -> bool {
    node.parent()
        .and_then(|body| body.parent())
        .is_some_and(|owner| owner.kind() == "impl_item")
}

fn is_tuple_field_type(node: &Node) -> bool {
    matches!(
        node.kind(),
        "type_identifier"
            | "generic_type"
            | "scoped_type_identifier"
            | "reference_type"
            | "primitive_type"
            | "tuple_type"
            | "array_type"
    )
}
