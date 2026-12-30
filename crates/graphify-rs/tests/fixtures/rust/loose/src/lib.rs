mod deep;
mod other;
use deep::item::Invoice;
use crate::other;

pub fn total(invoice: &Invoice) -> u32 {
    other::sum(invoice)
}
