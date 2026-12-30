use std::collections::HashMap;

/// Allowed hosts.
#[derive(Clone)]
pub struct Policy {
    pub hosts: Vec<Host>,
    pub by_name: HashMap<String, Box<Rule>>,
    pub nested: Option<(Host, [Rule; 2])>,
}

pub struct Host(pub super::Label, Rule, u16);

pub enum Rule {
    Allow(Host),
    Deny { host: Host, reason: super::Label },
    Always = 3,
}

pub union Bits {
    pub raw: u32,
    pub rule: std::mem::ManuallyDrop<Rule>,
}

pub type Rules = Vec<Rule>;

impl Policy {
    pub const LIMIT: usize = 4;

    pub fn new() -> Self {
        Self { hosts: Vec::new(), by_name: HashMap::new(), nested: None }
    }

    pub fn strict() -> Policy {
        Self::new().tighten()
    }

    pub fn tighten(self) -> Self {
        self.check();
        self
    }

    fn check(&self) -> Result<Rule, crate::Label> {
        Ok(Rule::Allow(Host(crate::shared(), Rule::Always, 1)))
    }
}

impl Default for Policy {
    fn default() -> Self {
        Policy::new()
    }
}
