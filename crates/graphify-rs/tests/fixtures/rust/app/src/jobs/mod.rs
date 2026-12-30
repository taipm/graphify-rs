use crate::store::{self, Bucket};

mod queue;

struct Result<T>(T);

impl<U> Bucket<U> {
    pub fn compact(&self) -> Result<U> {
        store::helper_two();
        self.add();
        queue::push_job();
        unreachable!()
    }
}

impl<U: Clone> Bucket<U> {
    pub fn dup(&self) -> usize { Bucket::<U>::len_of(self) }
    fn len_of(&self) -> usize { 0 }
}
