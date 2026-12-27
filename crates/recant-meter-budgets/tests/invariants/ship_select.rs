//! Tier 1 check for `scripts/ship/ci_select.py` (#750, #2653).

use crate::tiers::root;
use std::process::{Command, Stdio};

#[test]
fn ship_ci_selector_unit_tests_pass() {
    let ship_dir = root().join("scripts/ship");
    let mut test_files: Vec<String> = std::fs::read_dir(&ship_dir)
        .expect("read scripts/ship")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let is_unit_file = name.starts_with("test_")
                && name.ends_with(".py")
                && std::fs::read_to_string(e.path()).is_ok_and(|text| text.contains("unittest"));
            is_unit_file.then_some(name)
        })
        .collect();
    test_files.sort();
    assert!(
        test_files.len() >= 6,
        "expected >= 6 scripts/ship/test_*.py unittest files, found: {test_files:?}"
    );

    // Run each Python unittest module in parallel as independent child processes
    // so `invariants` finishes in ~2s instead of serializing 6+ modules.
    let children: Vec<_> = test_files
        .into_iter()
        .map(|file| {
            let child = Command::new("python3")
                .args(["-B", "-m", "unittest", &format!("scripts/ship/{file}")])
                .current_dir(root())
                .env("PYTHONPATH", &ship_dir)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("python3 runs scripts/ship unit tests");
            (file, child)
        })
        .collect();

    let mut failures = Vec::new();
    for (file, child) in children {
        let out = child
            .wait_with_output()
            .expect("wait for scripts/ship unit test");
        if !out.status.success() {
            failures.push(format!(
                "{file} failed ({}):\nstdout:\n{}\nstderr:\n{}",
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "scripts/ship unit tests failed:\n{}",
        failures.join("\n---\n")
    );
}
