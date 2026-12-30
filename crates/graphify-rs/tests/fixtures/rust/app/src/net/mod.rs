pub mod client;
pub(crate) mod retry;

pub fn remote_only(value: u32) -> u32 {
    value
}
