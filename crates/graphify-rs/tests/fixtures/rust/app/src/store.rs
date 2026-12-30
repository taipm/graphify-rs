use std::io::Result;
use core_types::Named as _;

pub struct Bucket<T> {
    items: Vec<T>,
}

impl<T> Bucket<T> {
    pub fn add(&mut self, item: T) {
        self.compact();
    }
}

#[derive(Default)]
pub struct Store;

impl Store {
    pub fn flush(&self) -> Result<()> {
        helper_two();
        Ok(())
    }

    pub fn persist(&self) {}
}

pub fn helper_two() {}

fn ignore() {}
struct Ignore;
fn E() {}
fn e() { E(); e(); ignore(); Ignore::build(); }
impl Ignore {
    fn build() -> Ignore { Ignore }
}
