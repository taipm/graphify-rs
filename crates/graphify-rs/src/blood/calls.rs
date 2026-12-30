// Ported from graphify/extractors/blood_ts.py:497-545

use std::collections::HashSet;

use crate::blood::Extract;
use crate::blood::names::{is_keyword, type_tokens};
use crate::blood::syntax::{callee, iter_call_exprs};
use crate::schema::RawCall;
use std::sync::Arc;

pub fn extract_calls(extract: &mut Extract<'_, '_>) {
    let bodies = extract.bodies.clone();
    let mut seen_pairs = HashSet::new();
    for (caller, body) in bodies {
        for call in iter_call_exprs(body) {
            let Some(function) = call.child_by_field_name("function") else {
                continue;
            };
            let Some(found) = callee(function, extract.source) else {
                continue;
            };
            if found.name.is_empty() || (!found.is_raw && is_keyword(&found.name)) {
                continue;
            }
            let line = call.start_position().row + 1;
            if found.is_member {
                extract.raw_calls.push(member_call(
                    extract,
                    &caller,
                    &found.name,
                    found.segments,
                    line,
                ));
                continue;
            }
            let label = format!("{}()", found.name);
            let target = extract.free_fns.get(&label).cloned().flatten();
            match target {
                Some(target) if target != caller => {
                    if seen_pairs.insert((caller.clone(), target.clone())) {
                        extract.add_edge(&caller, &target, "calls", line, Some("call"));
                    }
                }
                _ => extract
                    .raw_calls
                    .push(bare_call(extract, &caller, &found.name, line)),
            }
        }
    }
}

pub fn extract_type_refs(extract: &mut Extract<'_, '_>) {
    let sites = extract.type_refs.clone();
    for (source_nid, fragment, line, context) in sites {
        for token in type_tokens(&fragment) {
            let name = token.rsplit('.').next().unwrap_or(&token);
            if !name.chars().next().is_some_and(char::is_uppercase) {
                continue;
            }
            let target = extract.types.get(name).cloned().flatten();
            if let Some(target) = target
                && target != source_nid
            {
                extract.add_edge(&source_nid, &target, "references", line, Some(context));
            }
        }
    }
}

fn member_call(
    extract: &Extract<'_, '_>,
    caller: &str,
    callee: &str,
    segments: Option<Vec<String>>,
    line: usize,
) -> RawCall {
    let path = segments
        .filter(|parts| parts.len() >= 2)
        .map(|parts| parts.join("."));
    RawCall {
        caller_nid: Arc::from(caller.to_owned()),
        callee: Arc::from(callee.to_owned()),
        is_member_call: true,
        receiver: path,
        source_file: Arc::from(extract.path.to_owned()),
        source_location: Some(format!("L{line}")),
        ..RawCall::default()
    }
}

fn bare_call(extract: &Extract, caller: &str, callee: &str, line: usize) -> RawCall {
    RawCall {
        caller_nid: Arc::from(caller.to_owned()),
        callee: Arc::from(callee.to_owned()),
        source_file: Arc::from(extract.path.to_owned()),
        source_location: Some(format!("L{line}")),
        ..RawCall::default()
    }
}
