pub type Span = (usize, usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fixture {
    Typed(String),
    Untyped,
}
