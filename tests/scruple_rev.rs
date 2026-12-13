use std::process::Command;

#[test]
fn cargo_lock_and_node_image_use_the_same_scruple_rev_as_cargo_toml() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/check-scruple-rev.sh");
    let out = Command::new("bash").arg(script).output().expect("run script");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
