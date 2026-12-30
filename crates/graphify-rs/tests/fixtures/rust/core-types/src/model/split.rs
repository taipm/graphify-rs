use super::user::User;

impl User {
    pub fn rename(&self, _role: super::user::Role) -> &User {
        self.name();
        self
    }

    pub fn _rename(&self) {}
    pub fn Rename(&self) {}
}
