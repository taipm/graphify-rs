use super::retry::{with_backoff, /* spaced */ Backoff as Delay};
use ::core_types::Label;
use crate::store::Store;

pub struct Client {
    pub host: String,
}

pub struct Response;

impl Client {
    pub fn connect(host: &str) -> Self {
        Client { host: host.to_string() }
    }

    pub fn send(&self, value: u32) -> Response {
        with_backoff(value);
        self.log(value);
        self.persist();
        Response
    }

    fn log(&self, value: u32) {
        (*self).close();
        self.host.len();
    }

    pub fn close(&self) -> Delay {
        helper_two();
        Delay::default()
    }
}

impl Response {
    pub fn close(self) {}
}

impl From<Response> for Label {
    fn from(_: Response) -> Self {
        core_types::shared()
    }
}
