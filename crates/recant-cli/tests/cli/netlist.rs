//! End-to-end tests of the tool-free `recant netlist` subcommand.

use crate::support::{Temp, no_tools, recant_tools};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::{Command, Stdio};

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn check_json(raw: &str, expr: &str) {
    let mut child = Command::new("python3")
        .args([
            "-c",
            &format!("import json, sys; d = json.load(sys.stdin); assert {expr}, d"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3 starts");
    {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(raw.as_bytes())
            .expect("stdin write");
    }
    let out = child.wait_with_output().expect("python3 exits");
    assert!(
        out.status.success(),
        "json assertion failed: stderr={} input={raw:.300}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn netlist_emits_and_verifies_real_programs_without_tools() {
    let root = repo_root();
    let tools = no_tools();

    let qr = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let r = recant_tools(&["netlist", qr.to_str().unwrap(), "--verify"], &tools);
    assert_eq!(r.code, Exit::Ok, "stderr: {}", r.err);
    assert!(r.out.starts_with("// Buf:"));
    assert!(r.out.contains("module chacha_quarter_round ("));
    assert!(r.out.ends_with("endmodule\n"));
    assert!(
        r.err.contains(
            "module chacha_quarter_round: width=32 depth=47 stages=8843 (buf=6161 and=1000 xor=690 mux=992; fwd=5650 rev=3193) inputs=128 end_copies=2685 outputs=252 verified=1"
        ),
        "stderr: {}",
        r.err
    );

    let proc_rc = root.join("spec/lang/examples/scoped/chacha_qr_proc.rc");
    let dir = Temp::new("netlist-out");
    std::fs::create_dir_all(dir.path()).unwrap();
    let out_v = dir.path().join("qr_pair.v");
    let r = recant_tools(
        &[
            "netlist",
            proc_rc.to_str().unwrap(),
            "--zero",
            "out",
            "--top",
            "qr_pair",
            "--verify",
            "-o",
            out_v.to_str().unwrap(),
        ],
        &tools,
    );
    assert_eq!(r.code, Exit::Ok, "stderr: {}", r.err);
    assert!(r.err.is_empty(), "stderr: {}", r.err);
    assert!(
        r.out.contains(
            "module qr_pair: width=32 depth=47 stages=11519 (buf=7837 and=1375 xor=943 mux=1364; fwd=8326 rev=3193) inputs=256 end_copies=3781 outputs=284 verified=2"
        ),
        "stdout: {}",
        r.out
    );
    let text = std::fs::read_to_string(&out_v).unwrap();
    assert!(text.contains("module qr_pair ("));
    assert!(!text.contains("input [1:0] out_0_"));
    assert!(text.ends_with("endmodule\n"));

    let bitonic = root.join("spec/lang/examples/scoped/bitonic8.rc");
    let r = recant_tools(
        &[
            "netlist",
            bitonic.to_str().unwrap(),
            "--zero",
            "hist",
            "--verify",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r.code, Exit::Ok, "stderr: {}", r.err);
    assert_eq!(r.out.lines().count(), 1);
    check_json(
        &r.out,
        "d['schema']=='recant.netlist.v1' and d['top']=='bitonic8' and d['width']==32 and d['depth']==56 and d['stages']==20304 and d['gates']=={'buf':11448,'and':2784,'xor':1512,'mux':4560} and d['halves']=={'forward':15864,'reverse':4440} and d['inputs']==256 and d['end_copies']==9088 and d['outputs']==560 and d['verified_vectors']==5 and d['out'] is None and isinstance(d['verilog'], str) and 'module bitonic8 (' in d['verilog']",
    );

    let adder4 = root.join("crates/recant-netlist/kernels/adder4.rc");
    let adder_out = dir.path().join("adder4.v");
    let r = recant_tools(
        &[
            "netlist",
            adder4.to_str().unwrap(),
            "--width",
            "4",
            "--verify",
            "--json",
            "-o",
            adder_out.to_str().unwrap(),
        ],
        &tools,
    );
    assert_eq!(r.code, Exit::Ok, "stderr: {}", r.err);
    assert_eq!(r.out.lines().count(), 1);
    check_json(
        &r.out,
        "d['schema']=='recant.netlist.v1' and d['top']=='adder4' and d['width']==4 and d['depth']==7 and d['stages']==49 and d['gates']=={'buf':30,'and':2,'xor':13,'mux':4} and d['halves']=={'forward':38,'reverse':11} and d['inputs']==8 and d['end_copies']==24 and d['outputs']==7 and d['verified_vectors']==2 and d['out'] is not None and d['verilog'] is None",
    );
    let adder_v = std::fs::read_to_string(&adder_out).unwrap();
    assert_eq!(adder_v.matches("  lal2_").count(), 49);
}

#[test]
fn netlist_reports_exit_codes_for_usage_io_and_refusals() {
    let root = repo_root();
    let tools = no_tools();
    let qr = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let qr_s = qr.to_str().unwrap();

    let usage_cases: &[(&[&str], &str)] = &[
        (&["netlist"], "no input file"),
        (&["netlist", qr_s, qr_s], "second file"),
        (&["netlist", qr_s, "-o", qr_s], "would overwrite"),
        (&["netlist", qr_s, "--width", "0"], "1..=32"),
        (&["netlist", qr_s, "--width", "33"], "1..=32"),
        (&["netlist", qr_s, "--width", "abc"], "invalid value"),
        (&["netlist", qr_s, "--width", "+4"], "invalid value"),
        (&["netlist", qr_s, "--zero", ""], "cannot be empty"),
        (&["netlist", qr_s, "--zero", "a,"], "empty variable"),
        (&["netlist", qr_s, "--zero", "a,a"], "duplicate --zero"),
        (&["netlist", qr_s, "--top", "123bad"], "invalid Verilog top"),
        (&["netlist", qr_s, "--top", "module"], "invalid Verilog top"),
        (
            &["netlist", qr_s, "--top", "lal2_and"],
            "invalid Verilog top",
        ),
        (&["netlist", qr_s, "--width", "4", "--width", "8"], "twice"),
        (&["netlist", qr_s, "--zero", "a", "--zero", "b"], "twice"),
        (&["netlist", qr_s, "--verify", "--verify"], "twice"),
        (&["netlist", qr_s, "--opt", "--opt"], "twice"),
        (&["netlist", qr_s, "-o", ""], "needs a file path"),
    ];
    for &(args, needle) in usage_cases {
        let r = recant_tools(args, &tools);
        assert_eq!(r.code, Exit::Usage, "args {args:?}: stderr={}", r.err);
        assert!(r.err.contains(needle), "args {args:?}: stderr={}", r.err);
    }

    let missing = root.join("spec/lang/examples/does_not_exist_netlist.rc");
    let r = recant_tools(&["netlist", missing.to_str().unwrap()], &tools);
    assert_eq!(r.code, Exit::Io, "stderr: {}", r.err);

    let bad_dir = root.join("spec/lang/examples/no_such_dir/out.v");
    let r = recant_tools(&["netlist", qr_s, "-o", bad_dir.to_str().unwrap()], &tools);
    assert_eq!(r.code, Exit::Io, "stderr: {}", r.err);

    let assert_call = root.join("spec/lang/examples/assert_call.rc");
    let r = recant_tools(&["netlist", assert_call.to_str().unwrap()], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "stderr: {}", r.err);
    assert!(r.err.contains("exit assertion"), "stderr: {}", r.err);

    let r = recant_tools(&["netlist", qr_s, "--zero", "missing_var"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "stderr: {}", r.err);
    assert!(r.err.contains("unknown --zero"), "stderr: {}", r.err);
}
