mod jobs;
mod net;
mod store;

use core_types::{shared, Policy};
use facade::User;
use serde::{Deserialize, Serialize as Ser};
use crate::net::client::{self, Client};
use net::{client::Client as Http, retry};

#[derive(Deserialize)]
struct Config<R: Ser, const N: usize> {
    policy: Policy,
    owner: Option<User>,
    reader: R,
    extra: [facade::Label; N],
}

macro_rules! trace_call {
    ($name:expr) => {
        println!("{}", $name)
    };
}

fn main() {
    trace_call!("main");
    let http = Client::connect("host");
    http.send(1);
    Client::connect("x").send(2);
    Client { host: String::new() }.close();
    (&client::Client { host: String::new() }).close();
    client::Client::connect("y").send(3).close();
    retry::with_backoff(3);
    crate::net::retry::with_backoff(4);
    std::fs::read("x");
    let label = shared();
    drop(label);
    open_store().flush();
    println!("{} {}", render(1), remote_only(2));
    assert!(render(2) == render(3), "{}", local::inner(1));
    log::info!("{}", helper_two());
    html!(render(9));
    local::inner(2);
    local::missing();
    fn nested() { render(5); }
    Wrapper(1);
    Shape::Square(2);
}

fn open_store() -> store::Store {
    store::Store::default()
}

fn render(value: u32) -> u32 {
    trace_call!(value);
    render(value)
}

struct Wrapper(u32);

enum Shape {
    Square(u32),
}

mod local {
    pub fn inner(value: u32) -> u32 {
        value
    }
}
