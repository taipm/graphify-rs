// Ported from graphify/paths.py:349-544

use crate::resolve::paths::{file_name, parent};
use crate::schema::Node;

const TEST_DIRECTORIES: [&str; 5] = ["tests", "test", "spec", "specs", "__tests__"];
const TEST_NAME_PARTS: [&str; 4] = ["_test.", ".test.", ".spec.", "_spec."];

pub fn closest<'c>(candidates: &[&'c Node], caller_file: &str) -> Option<&'c Node> {
    let (tests, others): (Vec<&Node>, Vec<&Node>) = candidates
        .iter()
        .copied()
        .partition(|node| is_test_path(&node.source_file));
    let survivors = if tests.is_empty() || !is_test_path(caller_file) {
        others
    } else {
        tests
    };
    nearest(&survivors, caller_file)
}

fn nearest<'c>(candidates: &[&'c Node], caller_file: &str) -> Option<&'c Node> {
    let directory = parent(caller_file);
    let depth = |node: &Node| shared_depth(&node.source_file, caller_file);
    let deepest = candidates.iter().map(|node| depth(node)).max()?;
    let tiers: [&dyn Fn(&Node) -> bool; 3] = [
        &|node| node.source_file.as_ref() == caller_file,
        &|node| parent(&node.source_file) == directory,
        &|node| depth(node) == deepest,
    ];
    let mut closest = tiers.into_iter().map(|is_close| {
        let tier = candidates.iter().copied().filter(|node| is_close(node));
        tier.collect::<Vec<_>>()
    });
    match closest.find(|tier| !tier.is_empty())?.as_slice() {
        [winner] => Some(winner),
        _ => None,
    }
}

fn shared_depth(file: &str, other: &str) -> Option<usize> {
    let directory = parent(file)?.split('/');
    let other = parent(other)?.split('/');
    Some(directory.zip(other).take_while(|(a, b)| a == b).count())
}

fn is_test_path(path: &str) -> bool {
    let path = path.to_lowercase();
    let name = file_name(&path);
    path.split('/')
        .any(|segment| TEST_DIRECTORIES.contains(&segment))
        || name.starts_with("test_")
        || TEST_NAME_PARTS.iter().any(|part| {
            name.split_once(part)
                .is_some_and(|(_, extension)| !extension.is_empty())
        })
}
