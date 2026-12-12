use evolgit_core::environment::Environment;

#[test]
fn exposes_native_environment_and_links_git_crate() {
    let _native = Environment::Native;
    assert_eq!(evolgit_git::CRATE, "evolgit-git");
}
