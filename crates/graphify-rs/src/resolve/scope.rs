// Ported from graphify/symbol_resolution.py:357-421 and graphify/extract.py:11288-11308

use crate::resolve::crates::Crates;
use crate::resolve::paths::{file_name, parent, rust_stem};
use crate::schema::Node;
use crate::syntax::starts_uppercase;

const RELATIVE_ROOTS: [&str; 3] = ["crate", "super", "self"];

pub fn segments(qualifier: &str) -> Vec<&str> {
    qualifier
        .split("::")
        .filter_map(|segment| segment.split('<').next())
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect()
}

pub fn functions_in_module<'c>(
    qualifier: &str,
    candidates: &[&'c Node],
    caller_file: &str,
    crates: &Crates,
) -> Vec<&'c Node> {
    let segments = segments(qualifier);
    let names_a_module = segments
        .last()
        .is_some_and(|last| !RELATIVE_ROOTS.contains(last) && !starts_uppercase(last));
    candidates
        .iter()
        .copied()
        .filter(|node| {
            names_a_module
                && !node.label.starts_with('.')
                && crates.root(&node.source_file) == crates.root(caller_file)
                && is_module_file(&segments, &node.source_file)
        })
        .collect()
}

pub fn is_module_file(segments: &[&str], file: &str) -> bool {
    let (Some((last, outer)), Some(stem)) = (segments.split_last(), rust_stem(file)) else {
        return false;
    };
    match *last {
        "crate" => return matches!(stem, "lib" | "main"),
        "super" | "self" => return false,
        _ => {}
    }
    let directory = parent(file).unwrap_or_default();
    let mut cursor = if stem == *last {
        directory
    } else if stem == "mod" && file_name(directory) == *last {
        parent(directory).unwrap_or_default()
    } else {
        return false;
    };
    for segment in outer.iter().rev() {
        if RELATIVE_ROOTS.contains(segment) {
            break;
        }
        if file_name(cursor) != *segment {
            return false;
        }
        cursor = parent(cursor).unwrap_or_default();
    }
    true
}
