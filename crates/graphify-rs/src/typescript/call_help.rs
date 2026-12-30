use tree_sitter::Node;

use crate::schema::{Confidence, Edge, RawCall};
use crate::syntax::text;
use crate::typescript::Extractor;

pub fn constructor_of<'a>(file: &'a Extractor, class_id: &str) -> Option<&'a str> {
    file.methods
        .get(&(class_id.to_owned(), "constructor".to_owned()))
        .map(String::as_str)
}

pub fn constructed_type(object: Node, source: &str) -> Option<String> {
    if object.kind() != "new_expression" {
        return None;
    }
    let constructor = object.child_by_field_name("constructor")?;
    (constructor.kind() == "identifier").then(|| text(constructor, source).to_owned())
}

pub fn member_receiver(object: Node, source: &str) -> Option<String> {
    if object.kind() == "identifier" {
        return Some(text(object, source).to_owned());
    }
    if object.kind() != "member_expression" {
        return None;
    }
    let owner = object.child_by_field_name("object")?;
    let property = object.child_by_field_name("property")?;
    if property.kind() != "property_identifier" {
        return None;
    }
    let head = if owner.kind() == "this" {
        "this".to_owned()
    } else {
        member_receiver(owner, source)?
    };
    Some(format!("{head}.{}", text(property, source)))
}

pub fn owner_class<'a>(file: &'a Extractor, caller: &str) -> Option<&'a str> {
    file.methods
        .iter()
        .find(|(_, id)| id.as_str() == caller)
        .map(|((owner, _), _)| owner.as_str())
}

pub fn call_edge(
    source: &str,
    target: &str,
    path: &str,
    line: usize,
    confidence: Confidence,
) -> Edge {
    Edge {
        source: source.to_owned().into(),
        target: target.to_owned().into(),
        relation: "calls".to_owned().into(),
        context: Some("call".to_owned()),
        confidence,
        confidence_score: (confidence == Confidence::Inferred).then_some(0.85),
        source_file: path.to_owned().into(),
        source_location: Some(format!("L{line}")),
        weight: Some(1.0),
        ..Edge::default()
    }
}

pub fn raw(
    caller: &str,
    callee: &str,
    path: &str,
    line: usize,
    member: bool,
    receiver: Option<&str>,
    receiver_type: Option<&str>,
) -> RawCall {
    RawCall {
        caller_nid: caller.to_owned().into(),
        callee: callee.to_owned().into(),
        is_member_call: member,
        receiver: receiver.map(str::to_owned),
        receiver_type: receiver_type.map(str::to_owned),
        source_file: path.to_owned().into(),
        source_location: Some(format!("L{line}")),
        ..RawCall::default()
    }
}
