//! Tier 1 check for `scripts/ship/ci_select.py` (#750, #2653).

use crate::tiers::root;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

struct ChildGuard {
    dir: PathBuf,
    children: Vec<(String, Child, PathBuf)>,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        for (_, child, _) in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn discover_ship_test_modules() -> Vec<String> {
    let discover_py = "\
import sys, unittest
loader = unittest.TestLoader()
suite = loader.discover('scripts/ship', pattern='test_*.py')
if loader.errors:
    sys.stderr.write('\\n'.join(loader.errors) + '\\n')
    sys.exit(1)
mods = set()
def walk(s):
    for item in s:
        if isinstance(item, unittest.TestSuite):
            walk(item)
        else:
            mods.add(item.__class__.__module__)
walk(suite)
for m in sorted(mods):
    print(m)
";
    let out = Command::new("python3")
        .args(["-B", "-c", discover_py])
        .current_dir(root())
        .output()
        .expect("python3 discovers scripts/ship unittest modules");
    assert!(
        out.status.success(),
        "unittest discovery failed ({}):\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn ship_ci_selector_unit_tests_pass() {
    let ship_dir = root().join("scripts/ship");
    let modules = discover_ship_test_modules();
    assert!(
        modules.len() >= 6,
        "expected >= 6 scripts/ship unittest modules, found: {modules:?}"
    );

    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "recant-ship-select-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&tmp_dir).expect("create ship_select temp dir");
    let mut guard = ChildGuard {
        dir: tmp_dir.clone(),
        children: Vec::with_capacity(modules.len()),
    };

    // Run each discovered Python unittest module in parallel, redirecting
    // stdout/stderr to per-module files to avoid pipe deadlocks without threads.
    for module in modules {
        let log_path = tmp_dir.join(format!("{module}.log"));
        let out_file = File::create(&log_path).expect("create unittest log");
        let err_file = out_file.try_clone().expect("clone unittest log handle");
        let child = Command::new("python3")
            .args(["-B", "-m", "unittest", &module])
            .current_dir(root())
            .env("PYTHONPATH", &ship_dir)
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file))
            .spawn()
            .expect("python3 runs scripts/ship unit tests");
        guard.children.push((module, child, log_path));
    }

    let mut failures = Vec::new();
    guard.children.reverse();
    while let Some((module, mut child, log_path)) = guard.children.pop() {
        let status = child.wait().expect("wait for scripts/ship unit test");
        if !status.success() {
            let output = fs::read_to_string(&log_path).unwrap_or_default();
            failures.push(format!("{module} failed ({status}):\n{output}"));
        }
    }
    assert!(
        failures.is_empty(),
        "scripts/ship unit tests failed:\n{}",
        failures.join("\n---\n")
    );
}
