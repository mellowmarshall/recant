//! End-to-end tests of the tool-free `recant-netlist --emit-rc` CLI binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn temp_file(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "recant-netlist-emit-rc-{}-{id}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn run_bin(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_recant-netlist"))
        .env("RECANT_TOOLS", "/nonexistent/recant-tools-absent")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn emit_rc_writes_32bit_chacha_quarter_round_file_without_spice_tools() {
    let root = repo_root();
    let rc = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let out_v = temp_file("chacha_quarter_round.v");
    let res = run_bin(&[
        "--emit-rc",
        rc.to_str().unwrap(),
        "--verify",
        "-o",
        out_v.to_str().unwrap(),
    ]);
    assert!(
        res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let stdout = String::from_utf8(res.stdout).unwrap();
    assert!(stdout.contains("module chacha_quarter_round:"), "{stdout}");
    assert!(stdout.contains("width=32 "), "{stdout}");
    assert!(stdout.contains("verified=1"), "{stdout}");
    let v = std::fs::read_to_string(&out_v).unwrap();
    assert!(v.contains("module lal2_mux "));
    assert!(v.contains("module chacha_quarter_round ("));
    assert!(v.contains("  lal2_mux "));
    assert!(v.ends_with("endmodule\n"));
    let _ = std::fs::remove_file(&out_v);
    let _ = std::fs::remove_dir(out_v.parent().unwrap());
}

#[test]
fn emit_rc_streams_32bit_chacha_qr_proc_to_stdout_with_zero_and_top() {
    let root = repo_root();
    let rc = root.join("spec/lang/examples/scoped/chacha_qr_proc.rc");
    let res = run_bin(&[
        "--emit-rc",
        rc.to_str().unwrap(),
        "--zero",
        "out",
        "--top",
        "qr_pair",
        "--verify",
    ]);
    assert!(
        res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let stdout = String::from_utf8(res.stdout).unwrap();
    let stderr = String::from_utf8(res.stderr).unwrap();
    assert!(stdout.starts_with("// Buf:"));
    assert!(stdout.contains("module qr_pair ("));
    assert!(!stdout.contains("input [1:0] out_0_"));
    assert!(stderr.contains("module qr_pair:"), "{stderr}");
    assert!(stderr.contains("width=32 "), "{stderr}");
    assert!(stderr.contains("verified=2"), "{stderr}");
}

#[test]
fn emit_rc_4bit_adder_matches_kernel_stage_counts() {
    let root = repo_root();
    let rc = root.join("crates/recant-netlist/kernels/adder4.rc");
    let res = run_bin(&[
        "--emit-rc",
        rc.to_str().unwrap(),
        "--width",
        "4",
        "--verify",
    ]);
    assert!(
        res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let stdout = String::from_utf8(res.stdout).unwrap();
    let stderr = String::from_utf8(res.stderr).unwrap();
    assert!(stdout.contains("module adder4 ("));
    assert_eq!(stdout.matches("  lal2_").count(), 49);
    assert!(
        stderr.contains("module adder4: width=4 depth=7 stages=49 (buf=30 and=2 xor=13 mux=4; "),
        "{stderr}"
    );
    assert!(stderr.contains("verified=2"), "{stderr}");
}

#[test]
fn emit_rc_refuses_invalid_arguments_and_unsupported_programs() {
    let root = repo_root();
    let qr = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let proc_rc = root.join("spec/lang/examples/scoped/chacha_qr_proc.rc");
    let mem_rc = root.join("spec/lang/examples/memory/call_memory.rc");
    let qr_s = qr.to_str().unwrap();
    let proc_s = proc_rc.to_str().unwrap();
    let mem_s = mem_rc.to_str().unwrap();

    let bad_cases: &[(&[&str], &str)] = &[
        (&["--emit-rc"], "missing input"),
        (&["--emit-rc", qr_s, "--width", "0"], "1..=32"),
        (&["--emit-rc", qr_s, "--width", "33"], "1..=32"),
        (&["--emit-rc", qr_s, "--width", "abc"], "invalid --width"),
        (
            &["--emit-rc", qr_s, "--width", "8", "--width", "16"],
            "duplicate --width",
        ),
        (&["--emit-rc", qr_s, "--zero", "nope"], "unknown --zero"),
        (&["--emit-rc", qr_s, "--zero", "a,a"], "duplicate --zero"),
        (&["--emit-rc", qr_s, "--zero", ""], "cannot be empty"),
        (
            &["--emit-rc", qr_s, "--top", "123bad"],
            "invalid Verilog top",
        ),
        (
            &["--emit-rc", qr_s, "--top", "module"],
            "invalid Verilog top",
        ),
        (
            &["--emit-rc", qr_s, "--top", "lal2_and"],
            "invalid Verilog top",
        ),
        (&["--emit-rc", qr_s, "--bogus"], "unknown --emit-rc option"),
        (&["--emit-rc", "/nonexistent/missing.rc"], "No such file"),
        (
            &["--emit-rc", proc_s, "--zero", "a0", "--verify"],
            "ancilla",
        ),
        (&["--emit-rc", mem_s], "memory"),
    ];
    for (args, needle) in bad_cases {
        let res = run_bin(args);
        assert!(!res.status.success(), "expected failure for {args:?}");
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            stderr.contains(needle),
            "args {args:?}: expected {needle:?} in stderr: {stderr}"
        );
    }

    let no_runs = temp_file("no_runs.rc");
    std::fs::write(&no_runs, "a b\n\nprocedure main\n  b += a\n").unwrap();
    let res = run_bin(&["--emit-rc", no_runs.to_str().unwrap(), "--verify"]);
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("// run:"));
    let _ = std::fs::remove_file(&no_runs);
    let _ = std::fs::remove_dir(no_runs.parent().unwrap());

    let bad_stem = temp_file("bad-stem.rc");
    std::fs::write(&bad_stem, "a b\n\nprocedure main\n  b += a\n").unwrap();
    let res = run_bin(&["--emit-rc", bad_stem.to_str().unwrap()]);
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("--top NAME"));
    let _ = std::fs::remove_file(&bad_stem);
    let _ = std::fs::remove_dir(bad_stem.parent().unwrap());

    let in_precond_assert = temp_file("in_precond_assert.rc");
    std::fs::write(
        &in_precond_assert,
        "// run: [1, 2] -> [1, 3]\n// run: [0, 0] -> stop SAssert\na b\n\nprocedure main\n  b += a\n",
    )
    .unwrap();
    let res = run_bin(&["--emit-rc", in_precond_assert.to_str().unwrap(), "--verify"]);
    assert!(!res.status.success());
    assert!(
        String::from_utf8_lossy(&res.stderr).contains("in-precondition"),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let _ = std::fs::remove_file(&in_precond_assert);
    let _ = std::fs::remove_dir(in_precond_assert.parent().unwrap());

    let only_sfuel = temp_file("only_sfuel.rc");
    std::fs::write(
        &only_sfuel,
        "// run: [1, 2] -> stop SFuel with fuel 0\na b\n\nprocedure main\n  b += a\n",
    )
    .unwrap();
    let res = run_bin(&["--emit-rc", only_sfuel.to_str().unwrap(), "--verify"]);
    assert!(!res.status.success());
    assert!(
        String::from_utf8_lossy(&res.stderr).contains("at least one non-stopping"),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let _ = std::fs::remove_file(&only_sfuel);
    let _ = std::fs::remove_dir(only_sfuel.parent().unwrap());
}

#[test]
fn emit_rc_verifies_all_seven_control_flow_programs_and_refuses_caps() {
    let root = repo_root();
    let ok_cases: &[(&str, Option<&str>, &str, usize)] = &[
        ("spec/lang/examples/call_swap.rc", None, "call_swap", 1),
        (
            "spec/lang/examples/scoped/bitonic8.rc",
            Some("hist"),
            "bitonic8",
            5,
        ),
        (
            "spec/lang/examples/scoped/siphash_round.rc",
            Some("r,r_1"),
            "siphash_round",
            2,
        ),
        (
            "spec/lang/examples/scoped/param_swap_rot.rc",
            Some("t,r,w"),
            "param_swap_rot",
            2,
        ),
        (
            "spec/lang/examples/scoped/popcount.rc",
            Some("i"),
            "popcount",
            2,
        ),
        (
            "spec/lang/ed2027/range_totals.rc",
            Some("i,j"),
            "range_totals",
            2,
        ),
        (
            "spec/lang/ed2027/static_budgets.rc",
            Some("r,k,i,i_1"),
            "static_budgets",
            2,
        ),
    ];
    for &(rel, zeros, top, want_v) in ok_cases {
        let rc = root.join(rel);
        let out_v = temp_file(&format!("{top}.v"));
        let mut args = vec!["--emit-rc", rc.to_str().unwrap()];
        if let Some(z) = zeros {
            args.push("--zero");
            args.push(z);
        }
        args.push("--verify");
        args.push("-o");
        args.push(out_v.to_str().unwrap());
        let res = run_bin(&args);
        assert!(
            res.status.success(),
            "{rel}: stderr={}",
            String::from_utf8_lossy(&res.stderr)
        );
        let stdout = String::from_utf8(res.stdout).unwrap();
        assert!(
            stdout.contains(&format!("module {top}:")),
            "{rel}: {stdout}"
        );
        assert!(
            stdout.contains(&format!("verified={want_v}")),
            "{rel}: {stdout}"
        );
        let v = std::fs::read_to_string(&out_v).unwrap();
        assert!(v.contains(&format!("module {top} (")), "{rel}");
        assert!(v.ends_with("endmodule\n"), "{rel}");
        let _ = std::fs::remove_file(&out_v);
        let _ = std::fs::remove_dir(out_v.parent().unwrap());
    }

    let fail_cases: &[(&str, Option<&str>, &str)] = &[
        ("spec/lang/examples/assert_call.rc", None, "exit assertion"),
        (
            "spec/lang/examples/scoped/clamp_if.rc",
            Some("s__excess,s__clipped,out"),
            "exit assertion",
        ),
        ("spec/lang/examples/fibonacci.rc", None, "recursive"),
        (
            "spec/lang/examples/scoped/chacha20_block.rc",
            Some("r"),
            "gate nodes",
        ),
    ];
    for &(rel, zeros, needle) in fail_cases {
        let rc = root.join(rel);
        let mut args = vec!["--emit-rc", rc.to_str().unwrap()];
        if let Some(z) = zeros {
            args.push("--zero");
            args.push(z);
        }
        let res = run_bin(&args);
        assert!(!res.status.success(), "expected refusal for {rel}");
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(stderr.contains(needle), "{rel}: stderr={stderr}");
    }
}
