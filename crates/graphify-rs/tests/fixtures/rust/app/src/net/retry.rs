#[derive(Default)]
pub struct Backoff;

pub fn with_backoff(attempts: u32) -> Backoff {
    helper_two();
    crate::store::helper_two();
    Backoff
}
