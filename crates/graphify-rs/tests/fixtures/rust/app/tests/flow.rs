use app::net::remote_only;

mod support;

fn duplicate() {}

#[test]
fn flow() {
    duplicate();
    remote_only(1);
    support::fake();
    assert_eq!(make_world(), helper_two());
}
