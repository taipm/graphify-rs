// Ported from graphify/extractors/engine.py:16680-16820 and graphify/extract.py:16390-16470

use tree_sitter::Node;

use crate::builtins::LANGUAGE_GLOBALS;
use crate::schema::{Confidence, Edge, RawCall};
use crate::syntax::{children, line, named_children, text};
use crate::typescript::Extractor;

pub fn track_module_closures<'t>(root: Node<'t>, file: &mut Extractor<'t>) {
    for statement in crate::syntax::children(root) {
        let declaration = if statement.kind() == "export_statement" {
            statement
                .child_by_field_name("declaration")
                .unwrap_or(statement)
        } else {
            statement
        };
        if matches!(
            declaration.kind(),
            "lexical_declaration" | "variable_declaration"
        ) {
            track_const_closures(declaration, file);
            continue;
        }
        if statement.kind() != "expression_statement" {
            continue;
        }
        crate::syntax::walk_below(statement, |node| {
            if matches!(
                node.kind(),
                "arrow_function" | "function_expression" | "function" | "generator_function"
            ) {
                if let Some(body) = node.child_by_field_name("body")
                    && !file.bodies.iter().any(|(_, owned)| owned.id() == body.id())
                {
                    file.bodies.push((file.file_id.clone(), body));
                }
                return false;
            }
            true
        });
    }
}

fn track_const_closures<'t>(declaration: Node<'t>, file: &mut Extractor<'t>) {
    for child in crate::syntax::children(declaration) {
        if child.kind() != "variable_declarator" {
            continue;
        }
        let Some(name_node) = child.child_by_field_name("name") else {
            continue;
        };
        if name_node.kind() != "identifier" {
            continue;
        }
        let Some(value) = child.child_by_field_name("value").map(unwrap_value) else {
            continue;
        };
        if !matches!(value.kind(), "call_expression" | "new_expression") {
            continue;
        }
        let caller = binding_id(file, text(name_node, file.source));
        let mut closures = Vec::new();
        topmost_closures(value, &mut closures);
        for closure in closures {
            if let Some(body) = closure.child_by_field_name("body")
                && !file.bodies.iter().any(|(_, owned)| owned.id() == body.id())
            {
                file.bodies.push((caller.clone(), body));
            }
        }
    }
}

fn binding_id(file: &Extractor<'_>, name: &str) -> String {
    if let Some(id) = file.free.get(name) {
        return id.clone();
    }
    let written = crate::ids::make_id(&[&file.stem, name]);
    if file.seen.contains(&written) {
        written
    } else {
        file.file_id.clone()
    }
}

fn unwrap_value(mut node: Node<'_>) -> Node<'_> {
    while matches!(node.kind(), "as_expression" | "satisfies_expression") {
        let Some(inner) = named_children(node).into_iter().next() else {
            break;
        };
        node = inner;
    }
    node
}

fn topmost_closures<'t>(node: Node<'t>, out: &mut Vec<Node<'t>>) {
    for child in crate::syntax::children(node) {
        if matches!(
            child.kind(),
            "arrow_function" | "function_expression" | "function" | "generator_function"
        ) {
            out.push(child);
        } else {
            topmost_closures(child, out);
        }
    }
}

pub fn extract(file: &Extractor) -> (Vec<Edge>, Vec<RawCall>) {
    let mut edges = Vec::new();
    let mut raw_calls = file.pending.clone();
    for (caller, body) in &file.bodies {
        walk(file, *body, caller, true, &mut edges, &mut raw_calls);
    }
    (edges, raw_calls)
}

fn walk(
    file: &Extractor,
    node: Node,
    caller: &str,
    refs: bool,
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    if matches!(
        node.kind(),
        "function_declaration"
            | "generator_function_declaration"
            | "method_definition"
            | "arrow_function"
            | "function_expression"
            | "function"
            | "generator_function"
    ) {
        let tracked = node
            .child_by_field_name("body")
            .is_some_and(|body| file.bodies.iter().any(|(_, owned)| owned.id() == body.id()));
        let nested_declaration = matches!(
            node.kind(),
            "function_declaration" | "generator_function_declaration"
        );
        let closure = matches!(
            node.kind(),
            "arrow_function" | "function_expression" | "function" | "generator_function"
        );
        if tracked {
            return;
        }
        if !closure && !nested_declaration && node.kind() != "method_definition" {
            return;
        }
    }
    match node.kind() {
        "call_expression" | "new_expression" => call(file, node, caller, refs, edges, raw_calls),
        "jsx_opening_element" | "jsx_self_closing_element" => {
            jsx(file, node, caller, edges, raw_calls);
        }
        "object" | "array" if refs => collection(file, node, caller, raw_calls),
        _ => {}
    }
    let child_refs = refs && node.kind() != "method_definition";
    for child in children(node) {
        walk(file, child, caller, child_refs, edges, raw_calls);
    }
}

fn mark_method(mut call: RawCall, refs: bool) -> RawCall {
    if !refs {
        call.context = Some("method".to_owned());
    }
    call
}

fn call(
    file: &Extractor,
    node: Node,
    caller: &str,
    refs: bool,
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    let function = if node.kind() == "new_expression" {
        node.child_by_field_name("constructor")
    } else {
        node.child_by_field_name("function")
    };
    let Some(function) = function else {
        return;
    };
    let line = line(node);
    match function.kind() {
        "identifier" | "type_identifier" => {
            let written = text(function, file.source);
            if shadowed(function, written, file.source) {
                return;
            }
            let callee = file
                .import_aliases
                .get(written)
                .map(String::as_str)
                .unwrap_or(written);
            if callee == "require" || LANGUAGE_GLOBALS.contains(&callee) {
                return;
            }
            let local = file
                .free
                .get(written)
                .or_else(|| file.free.get(callee))
                .or_else(|| file.classes.get(callee))
                .cloned();
            let imported = if let Some(ref target) = local {
                let local_target = target.starts_with(&crate::ids::make_id(&[&file.stem]));
                if local_target || node.kind() == "call_expression" {
                    let target = constructor_of(file, target).unwrap_or(target).to_owned();
                    edges.push(call_edge(
                        caller,
                        &target,
                        file.path,
                        line,
                        Confidence::Extracted,
                    ));
                }
                !local_target
            } else {
                true
            };
            if local.is_none()
                || (imported && node.kind() == "call_expression")
                || (imported && node.kind() == "new_expression")
            {
                raw_calls.push(mark_method(
                    raw(caller, callee, file.path, line, false, None, None),
                    refs,
                ));
            }
        }
        "member_expression" => {
            let Some(property) = function.child_by_field_name("property") else {
                return;
            };
            let callee = text(property, file.source);
            let object = function.child_by_field_name("object");
            if object.is_some_and(|object| object.kind() == "this") {
                if let Some(owner) = owner_class(file, caller)
                    && let Some(target) = file.methods.get(&(owner.to_owned(), callee.to_owned()))
                {
                    edges.push(call_edge(
                        caller,
                        target,
                        file.path,
                        line,
                        Confidence::Extracted,
                    ));
                    return;
                }
                raw_calls.push(mark_method(
                    raw(
                        caller,
                        callee,
                        file.path,
                        line,
                        true,
                        Some("this"),
                        owner_class(file, caller),
                    ),
                    refs,
                ));
                return;
            }
            if object.is_some_and(|object| object.kind() == "super") {
                raw_calls.push(mark_method(
                    raw(
                        caller,
                        callee,
                        file.path,
                        line,
                        true,
                        Some("super"),
                        owner_class(file, caller),
                    ),
                    refs,
                ));
                return;
            }
            let receiver = object.and_then(|object| member_receiver(object, file.source));
            let receiver_type = object.and_then(|object| constructed_type(object, file.source));
            raw_calls.push(mark_method(
                raw(
                    caller,
                    callee,
                    file.path,
                    line,
                    true,
                    receiver.as_deref(),
                    receiver_type.as_deref(),
                ),
                refs,
            ));
        }
        _ => {}
    }
    if refs && let Some(args) = node.child_by_field_name("arguments") {
        for arg in named_children(args) {
            if arg.kind() != "identifier" {
                continue;
            }
            indirect(file, arg, caller, "argument", raw_calls);
        }
    }
    let _ = named_children;
}

fn collection(file: &Extractor, node: Node, caller: &str, raw_calls: &mut Vec<RawCall>) {
    for child in named_children(node) {
        let ident = if (node.kind() == "array" && child.kind() == "identifier")
            || child.kind() == "shorthand_property_identifier"
        {
            Some(child)
        } else if child.kind() == "pair" {
            child
                .child_by_field_name("value")
                .filter(|value| value.kind() == "identifier")
        } else {
            None
        };
        if let Some(ident) = ident {
            indirect(file, ident, caller, "collection", raw_calls);
        }
    }
}

fn indirect(
    file: &Extractor,
    ident: Node,
    caller: &str,
    context: &str,
    raw_calls: &mut Vec<RawCall>,
) {
    let name = text(ident, file.source);
    if shadowed(ident, name, file.source) {
        return;
    }
    raw_calls.push(RawCall {
        caller_nid: caller.to_owned().into(),
        callee: name.to_owned().into(),
        indirect: true,
        context: Some(context.to_owned()),
        source_file: file.path.to_owned().into(),
        source_location: Some(format!("L{}", crate::syntax::line(ident))),
        ..RawCall::default()
    });
}

fn shadowed(node: Node, name: &str, source: &str) -> bool {
    let mut current = node.parent();
    while let Some(scope) = current {
        if matches!(
            scope.kind(),
            "function_declaration"
                | "generator_function_declaration"
                | "method_definition"
                | "arrow_function"
                | "function_expression"
                | "function"
                | "generator_function"
        ) && binds(scope, name, source)
        {
            return true;
        }
        if scope.kind() == "for_in_statement"
            && scope
                .child_by_field_name("left")
                .is_some_and(|left| pattern_binds(left, name, source))
        {
            return true;
        }
        if scope.kind() == "catch_clause"
            && scope
                .child_by_field_name("parameter")
                .is_some_and(|param| pattern_binds(param, name, source))
        {
            return true;
        }
        current = scope.parent();
    }
    false
}

fn binds(scope: Node, name: &str, source: &str) -> bool {
    if let Some(params) = scope.child_by_field_name("parameters")
        && named_children(params).into_iter().any(|param| {
            let pattern = param.child_by_field_name("pattern").unwrap_or(param);
            pattern_binds(pattern, name, source)
        })
    {
        return true;
    }
    if scope.kind() == "arrow_function"
        && scope
            .child_by_field_name("parameter")
            .is_some_and(|param| text(param, source) == name)
    {
        return true;
    }
    let Some(body) = scope.child_by_field_name("body") else {
        return false;
    };
    let mut found = false;
    crate::syntax::walk_below(body, |node| {
        if matches!(
            node.kind(),
            "function_declaration"
                | "generator_function_declaration"
                | "method_definition"
                | "arrow_function"
                | "function_expression"
                | "function"
                | "generator_function"
        ) {
            return false;
        }
        if node.kind() == "variable_declarator"
            && node
                .child_by_field_name("name")
                .is_some_and(|bound| pattern_binds(bound, name, source))
        {
            found = true;
            return false;
        }
        true
    });
    found
}

fn pattern_binds(pattern: Node, name: &str, source: &str) -> bool {
    if pattern.kind() == "identifier" || pattern.kind() == "shorthand_property_identifier_pattern" {
        return text(pattern, source) == name;
    }
    let mut found = false;
    crate::syntax::walk_below(pattern, |node| {
        if matches!(
            node.kind(),
            "identifier" | "shorthand_property_identifier_pattern"
        ) && text(node, source) == name
        {
            found = true;
            return false;
        }
        true
    });
    found
}

fn jsx(
    file: &Extractor,
    node: Node,
    caller: &str,
    edges: &mut Vec<Edge>,
    raw_calls: &mut Vec<RawCall>,
) {
    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    if name_node.kind() != "identifier" {
        return;
    }
    let callee = text(name_node, file.source);
    if !callee.chars().next().is_some_and(char::is_uppercase) || LANGUAGE_GLOBALS.contains(&callee)
    {
        return;
    }
    let line = line(node);
    if let Some(target) = file.free.get(callee).or_else(|| file.classes.get(callee)) {
        edges.push(call_edge(
            caller,
            target,
            file.path,
            line,
            Confidence::Extracted,
        ));
        if target.starts_with(&crate::ids::make_id(&[&file.stem])) {
            return;
        }
    }
    raw_calls.push(raw(caller, callee, file.path, line, false, None, None));
}

use crate::typescript::call_help::{
    call_edge, constructed_type, constructor_of, member_receiver, owner_class, raw,
};
