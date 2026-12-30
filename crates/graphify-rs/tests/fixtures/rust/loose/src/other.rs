use self::missing::Thing;
use super::deep;

pub fn sum(invoice: &dyn Fn(Thing) -> crate::deep::item::Invoice) -> u32 {
    invoice.amount();
    helper_two();
    0
}
