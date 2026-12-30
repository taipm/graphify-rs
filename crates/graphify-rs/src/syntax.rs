use tree_sitter::Node;

pub fn text<'t>(node: Node<'t>, source: &'t str) -> &'t str {
    source.get(node.byte_range()).unwrap_or_default()
}

pub fn field_text<'t>(node: Node<'t>, field: &str, source: &'t str) -> Option<&'t str> {
    node.child_by_field_name(field)
        .map(|child| text(child, source))
        .filter(|text| !text.is_empty())
}

pub fn line(node: Node) -> usize {
    node.start_position().row + 1
}

pub fn children(node: Node) -> Vec<Node> {
    node.children(&mut node.walk()).collect()
}

pub fn named_children(node: Node) -> Vec<Node> {
    node.named_children(&mut node.walk()).collect()
}

pub fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    children(node)
        .into_iter()
        .find(|child| child.kind() == kind)
}

pub fn fields<'t>(node: Node<'t>, field: &str) -> Vec<Node<'t>> {
    node.children_by_field_name(field, &mut node.walk())
        .collect()
}

pub fn ancestors(node: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.parent(), Node::parent)
}

/// Visits the descendants of `root` in source order; `enter` decides whether to go below a node.
pub fn walk_below<'t>(root: Node<'t>, mut enter: impl FnMut(Node<'t>) -> bool) {
    let mut stack = children(root);
    stack.reverse();
    while let Some(node) = stack.pop() {
        if enter(node) {
            stack.extend(children(node).into_iter().rev());
        }
    }
}

pub fn starts_uppercase(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

pub fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(char::is_numeric)
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}
