pub mod model;
mod policy;

pub use policy::Policy;

pub trait Named {
    const KIND: u8;
    type Key;
    fn name(&self) -> String;
    fn describe(&self) -> Label {
        Self::fallback();
        self.name();
        Label(self.name())
    }
}

pub trait Audited<T>: Named + From<Label> + Fn(Policy) -> Label
where
    T: Clone,
{
    fn audit(&self, entry: T) -> Policy;
}

pub struct Label(pub String);

pub fn shared() -> Label {
    Label(String::new())
}
