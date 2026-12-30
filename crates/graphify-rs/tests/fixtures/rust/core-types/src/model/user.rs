use super::super::Label;
use crate::{Named, model::{self, inline::*}, policy::Policy as Rules};

pub enum Role {
    Admin,
    Guest(Label),
}

pub struct User {
    role: Role,
    rules: Rules,
}

impl Named for User {
    const KIND: u8 = 1;
    type Key = Role;
    fn name(&self) -> String {
        format!("{}", initials(self))
    }
}

impl crate::Audited<Role> for User {
    fn audit(&self, entry: Role) -> Rules {
        self.rename(entry);
        Rules::strict()
    }
}

impl<'a> From<&'a Role> for User {
    fn from(role: &'a Role) -> Self {
        make(Role::Admin)
    }
}

fn initials(user: &User) -> String {
    helper(Role::Admin);
    String::new()
}

pub fn make(role: Role) -> User {
    let user = User { role, rules: Rules::new() };
    user
}
