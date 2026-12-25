use super::{Z3, write_script_with_rlimit};
use std::os::unix::fs::PermissionsExt;

fn fake(name: &str, out: &str, code: i32) -> Z3 {
    let dir = std::env::temp_dir().join(format!("recant-fake-z3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary dir");
    let bin = dir.join(name);
    let script = format!("#!/bin/sh\ncat > /dev/null\nprintf '{out}'\nexit {code}\n");
    std::fs::write(&bin, script).expect("the script");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("mode");
    Z3 {
        bin: Some(bin),
        lock: None,
        record: None,
    }
}

#[test]
fn a_run_that_does_not_end_well_is_an_error() {
    let killed = fake("killed", "sat\\n", 137).run_for("(check-sat)\n", 10);
    assert!(killed.is_err(), "{killed:?}");
    let guard = fake("guard", "timeout\\n", 0).run_for("(check-sat)\n", 10);
    assert!(guard.is_err(), "{guard:?}");
    let fine = fake(
        "fine",
        "sat\\n(:rlimit 120)\\nunsat\\n(:rlimit 450)\\n((x #x04))\\n",
        0,
    )
    .run_for("(check-sat)\n", 10)
    .expect("a clean run");
    assert_eq!(fine.stdout, "sat\nunsat\n((x #x04))\n");
    assert_eq!(fine.rlimit, 450);
    let dir = std::env::temp_dir().join(format!("recant-fake-z3-{}", std::process::id()));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn verified_version_checks_missing_mismatch_and_pinned_binary() {
    let dir = std::env::temp_dir().join(format!("recant-verify-z3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary dir");

    let missing = dir.join("missing-z3");
    let missing_err = super::verified_version(&missing).expect_err("missing binary fails");
    assert!(missing_err.contains("is missing"), "{missing_err}");

    let fake_bin = dir.join("fake-z3");
    let payload = b"#!/bin/sh\necho Z3 version 5.3.3 fake\n";
    std::fs::write(&fake_bin, payload).expect("write fake binary");
    let mismatch_err = super::verified_version(&fake_bin).expect_err("mismatch binary fails");
    assert!(
        mismatch_err.contains(&crate::sha256::hex(payload)),
        "{mismatch_err}"
    );
    assert!(
        mismatch_err.contains(super::binary_sha256()),
        "{mismatch_err}"
    );

    let _ = std::fs::remove_dir_all(&dir);

    let live = super::binary_path();
    if live.is_file() {
        let line = super::verified_version(&live).expect("pinned Z3 binary verifies");
        let want = format!("Z3 version {} ", super::version());
        assert!(line.starts_with(&want), "{line}");
    }
}

#[test]
fn write_script_with_rlimit_matches_replace() {
    let large = format!(
        "(set-logic QF_BV)\n{}(check-sat)\n(reset)\n{}(check-sat)\n(get-value (x))",
        "(assert (= (_ bv0 32) (_ bv0 32)))\n".repeat(2500),
        "(assert (= (_ bv1 32) (_ bv1 32)))\n".repeat(2500)
    );
    let zero_nl = "(declare-const x Bool)\n(assert x)\n";
    let zero_raw = "(declare-const x Bool)\n(assert x)";
    let one_tail = "(assert x)\n(check-sat)\n(get-value (x))";
    let mixed = "(check-sat)\n(reset)\n(check-sat)\n(check-sat)";
    let cases: [(&str, &str); 9] = [
        ("empty", ""),
        ("zero-with-nl", zero_nl),
        ("zero-no-nl", zero_raw),
        ("unterminated-check-sat", "(check-sat)"),
        ("one-exact", "(check-sat)\n"),
        ("one-with-tail-no-nl", one_tail),
        ("two-adjacent", "(check-sat)\n(check-sat)\n"),
        ("mixed-trailing", mixed),
        ("multi-chunk-large", &large),
    ];
    for (name, script) in cases {
        let expected = script.replace("(check-sat)\n", "(check-sat)\n(get-info :rlimit)\n");
        let mut streamed = Vec::new();
        write_script_with_rlimit(&mut streamed, script).expect("stream");
        assert_eq!(streamed, expected.as_bytes(), "case {name}");
    }
}

fn fake_early(dir: &std::path::Path, name: &str, out: &str, code: i32) -> Z3 {
    std::fs::create_dir_all(dir).expect("a temporary dir");
    let bin = dir.join(name);
    let script = format!("#!/bin/sh\nexec <&-\nprintf '{out}'\nexit {code}\n");
    std::fs::write(&bin, script).expect("the script");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("mode");
    Z3 {
        bin: Some(bin),
        lock: None,
        record: None,
    }
}

#[test]
fn early_exit_preserves_error_and_rejects_short_write() {
    let dir = std::env::temp_dir().join(format!("recant-fake-z3-early-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut big = "(set-logic QF_BV)\n".to_string();
    for _ in 0..8000 {
        big.push_str("(assert (= (_ bv0 32) (_ bv0 32)))\n");
    }
    big.push_str("(check-sat)\n");
    assert!(big.len() > 128 * 1024);

    let err_z3 = fake_early(&dir, "early-err", "(error \"early\")\\n", 1);
    let err = err_z3.run_for(&big, 10).expect_err("early error fails");
    assert!(err.contains("(error \"early\")"), "{err}");
    assert!(!err.contains("writing the query"), "{err}");

    let ok_z3 = fake_early(&dir, "early-ok", "sat\\n", 0);
    let short = ok_z3.run_for(&big, 10).expect_err("short write fails");
    assert!(short.contains("writing the query"), "{short}");

    let _ = std::fs::remove_dir_all(&dir);
}
