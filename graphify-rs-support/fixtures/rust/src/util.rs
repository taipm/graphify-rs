pub struct Counter {
    pub value: u32,
}

impl Counter {
    pub fn new() -> Self {
        Counter { value: 0 }
    }

    pub fn bump(&mut self) -> u32 {
        self.value += 1;
        normalize(self.value)
    }
}

pub fn normalize(v: u32) -> u32 {
    v % 100
}

pub const LIMIT: u32 = 100;
