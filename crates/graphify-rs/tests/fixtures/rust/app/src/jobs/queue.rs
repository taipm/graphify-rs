use super::super::net::client::Client;
use super::Bucket;

pub fn push_job() {
    duplicate();
    Client::connect("queue");
    let jobs: Bucket<Client>;
    Job::start_all().finish();
}

pub fn duplicate() {}

pub struct Job;

impl Job {
    fn start_all() -> Self { Job }
    fn finish(self) {}
}
