use super::super::other as others;

pub struct Invoice;

impl Invoice {
    pub fn amount(&self) -> u32 {
        (self).tax()
    }

    fn tax(&self) -> u32 {
        others::sum(self)
    }
}

impl<T> Iterator for &mut Paged<'_, T>
where
    T: for<'a> Fn(&'a Invoice) -> Page,
{
    type Item = Page;
}
