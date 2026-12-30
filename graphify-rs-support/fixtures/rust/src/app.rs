use crate::util::{normalize, Counter};

pub fn run() -> u32 {
    let mut c = Counter::new();
    let v = c.bump();
    helper(v)
}

fn helper(v: u32) -> u32 {
    normalize(v) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_is_small() {
        assert_eq!(run(), 2);
    }
}
