//! Tier 1 check for `scripts/fleet/env_reads.py` and `env_reads_shell.py` (#569).

use crate::tiers::root;
use std::process::Command;

#[test]
fn fleet_env_reads_scanner_unit_tests_pass() {
    let out = Command::new("python3")
        .args([
            "-B",
            "-m",
            "unittest",
            "discover",
            "-s",
            "scripts/fleet",
            "-p",
            "test_*.py",
        ])
        .current_dir(root())
        .output()
        .expect("python3 runs scripts/fleet unit tests");
    assert!(
        out.status.success(),
        "scripts/fleet unit tests failed ({}):\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
