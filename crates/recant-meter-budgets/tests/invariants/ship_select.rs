//! Tier 1 check for `scripts/ship/ci_select.py` (#750).

use crate::tiers::root;
use std::process::Command;

#[test]
fn ship_ci_selector_unit_tests_pass() {
    let out = Command::new("python3")
        .args([
            "-B",
            "-m",
            "unittest",
            "discover",
            "-s",
            "scripts/ship",
            "-p",
            "test_*.py",
        ])
        .current_dir(root())
        .output()
        .expect("python3 runs scripts/ship unit tests");
    assert!(
        out.status.success(),
        "scripts/ship unit tests failed ({}):\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
