pub mod user;

pub use self::user::User;
pub(crate) use super::Named;

pub static DEFAULT_USER: Option<User> = None;
pub const _: () = ();

pub mod inline {
    use super::user as people;
    use super::user::Role;

    pub fn helper(role: Role) -> people::User {
        super::user::make(role)
    }
}

pub fn first() -> User {
    inline::helper(user::Role::Admin)
}

pub fn split() {}
