use std::process::Command;

use crate::cli_harness::{ScratchDir, emu_file, emu_program, fail_output, ok_text};
use crate::cli_json_disasm::{Json, json};

const MID: &str = ".mem 4\n.pc 2\n  ADDI r1, 1\n  ADDI r2, 2\n  ADDI r3, 3\n  XORI r4, 5\n  HALT\n";

fn rejected(args: &[&str], file: &str, message: &str) {
    let (stdout, stderr) = fail_output(&emu_program(file, args));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains(message), "{args:?}: {stderr}");
    assert!(stderr.contains("usage: recant-emu"), "{args:?}: {stderr}");
}

fn run_dirs(j: &Json) -> (&str, &str) {
    (j.str("forward.dir"), j.str("backward.dir"))
}

#[test]
fn round_trip_restores_a_reversible_program() {
    let text = ok_text(&emu_program("ex_loop.s", &["--round-trip"]));
    assert_eq!(
        text,
        "round-trip: forward run stops with THalt after 21 steps; backward run completes 21 steps\n\
         ok: initial machine restored\n"
    );
    let out = emu_program("ex_loop.s", &["--round-trip", "--json", "--stats"]);
    ok_text(&out);
    let j = json(&out);
    assert_eq!(j.str("mode"), "round-trip");
    assert!(j.bool("ok") && j.bool("restored"));
    assert_eq!(j.str("forward.trap"), "THalt");
    assert_eq!(j.num("forward.steps"), 21);
    assert_eq!(j.str("forward.dir"), "F");
    assert_eq!(j.at("backward.trap"), &Json::Null);
    assert_eq!(j.str("backward.dir"), "B");
    assert_eq!(j.num("backward.steps"), 21);
    assert_eq!(j.get("mismatch"), &Json::Null);
    assert_eq!(j.num("stats.forward.steps"), 21);
    assert_eq!(j.num("stats.backward.steps"), 21);
    assert_eq!(j.num("stats.backward.ops.branch"), 10);
}

#[test]
fn round_trip_fails_on_a_horizon() {
    let out = emu_program("op_in_exch.s", &["--round-trip", "--json"]);
    let (_, stderr) = fail_output(&out);
    assert!(stderr.is_empty(), "{stderr}");
    let j = json(&out);
    assert!(!j.bool("ok") && !j.bool("restored"));
    assert_eq!(j.str("forward.trap"), "THalt");
    assert_eq!(j.num("forward.steps"), 4);
    assert_eq!(j.str("backward.trap"), "THorizon");
    assert_eq!(j.num("backward.steps"), 1);
    assert_eq!(
        j.str("mismatch"),
        "backward run stopped with THorizon after 1 of 4 steps"
    );

    let (text, _) = fail_output(&emu_program("op_out_commit.s", &["--round-trip"]));
    assert!(
        text.contains("failed: backward run stopped with THorizon after 1 of 5 steps"),
        "{text}"
    );
}

#[test]
fn round_trip_fails_at_the_step_limit() {
    let out = emu_program("ex_loop.s", &["--round-trip", "--json", "--steps", "5"]);
    fail_output(&out);
    let j = json(&out);
    assert!(!j.bool("ok") && !j.bool("restored"));
    assert_eq!(j.at("forward.trap"), &Json::Null);
    assert_eq!(j.num("forward.steps"), 5);
    assert_eq!(j.get("backward"), &Json::Null);
    assert_eq!(
        j.str("mismatch"),
        "forward run reaches the step limit after 5 steps"
    );
    let (text, _) = fail_output(&emu_program("ex_loop.s", &["--round-trip", "--steps", "5"]));
    assert!(text.contains("backward run not run"), "{text}");
}

#[test]
fn round_trip_from_mid_program_returns_to_the_start_pc() {
    let at_halt = MID.replace(".pc 2", ".pc 4");
    let dir = ScratchDir::new("rt-mid", &[("mid.s", MID), ("at_halt.s", &at_halt)]);
    let mid = dir.file("mid.s");
    assert_eq!(
        ok_text(&emu_file(&["--round-trip"], &mid)),
        "round-trip: forward run stops with THalt after 2 steps; backward run completes 2 steps\n\
         ok: initial machine restored\n"
    );
    let out = emu_file(&["--round-trip", "--json"], &mid);
    ok_text(&out);
    let j = json(&out);
    assert!(j.bool("ok") && j.bool("restored"));
    assert_eq!(run_dirs(&j), ("F", "B"));
    assert_eq!(j.str("forward.trap"), "THalt");
    assert_eq!(j.num("forward.steps"), 2);
    assert_eq!(j.at("backward.trap"), &Json::Null);
    assert_eq!(j.num("backward.steps"), 2);

    let halt = dir.file("at_halt.s");
    let j = json(&emu_file(&["--round-trip", "--json"], &halt));
    assert!(j.bool("restored"));
    assert_eq!(j.num("forward.steps"), 0);
    assert_eq!(j.num("backward.steps"), 0);
}

#[test]
fn round_trip_started_backward_labels_each_run_by_its_direction() {
    let bwd_src = MID.replace(".pc 2", ".pc 2\n.dir bwd");
    let dir = ScratchDir::new("rt-bwd", &[("bwd.s", &bwd_src)]);
    let bwd = dir.file("bwd.s");
    let text = ok_text(&emu_file(&["--round-trip", "--stats"], &bwd));
    assert!(
        text.starts_with(
            "round-trip: backward run stops with TPc after 2 steps; forward run completes 2 steps\n\
             ok: initial machine restored\n"
        ),
        "{text}"
    );
    let (b, f) = (
        text.find("stats (backward):"),
        text.find("stats (forward):"),
    );
    assert!(b.is_some() && f.is_some() && b < f, "{text}");
    let out = emu_file(&["--round-trip", "--json"], &bwd);
    ok_text(&out);
    let j = json(&out);
    assert_eq!(run_dirs(&j), ("B", "F"));
    assert_eq!(j.str("forward.trap"), "TPc");
    assert_eq!(j.num("forward.steps"), 2);
    assert_eq!(j.at("backward.trap"), &Json::Null);
    assert_eq!(j.num("backward.steps"), 2);

    let out = emu_program("ex_loop.s", &["--round-trip", "--json", "--backward"]);
    ok_text(&out);
    let j = json(&out);
    assert_eq!(run_dirs(&j), ("B", "F"));
    assert_eq!(j.num("forward.steps"), 0);
    assert_eq!(j.num("backward.steps"), 0);
    let text = ok_text(&emu_program("ex_loop.s", &["--round-trip", "--backward"]));
    assert!(
        text.starts_with(
            "round-trip: backward run stops with TPc after 0 steps; forward run completes 0 steps\n"
        ),
        "{text}"
    );
}

#[test]
fn round_trip_horizons_step_limits_and_overrides_still_hold() {
    let (text, _) = fail_output(&emu_program("op_burn.s", &["--round-trip"]));
    assert!(
        text.contains("failed: backward run stopped with THorizon after 1 of 3 steps"),
        "{text}"
    );
    let out = emu_program("ex_loop.s", &["--round-trip", "--json", "--steps", "0"]);
    assert_eq!(out.status.code(), Some(1));
    let j = json(&out);
    assert_eq!(j.num("forward.steps"), 0);
    assert_eq!(j.get("backward"), &Json::Null);
    assert_eq!(
        j.str("mismatch"),
        "forward run reaches the step limit after 0 steps"
    );
    let dir = ScratchDir::new("rt-overrides", &[("mid.s", MID)]);
    let args = [
        "--round-trip",
        "--json",
        "--reg",
        "r5=7",
        "--mem",
        "1=9",
        "--input",
        "3",
    ];
    let out = emu_file(&args, &dir.file("mid.s"));
    ok_text(&out);
    assert!(json(&out).bool("restored"));
}

#[test]
fn trace_limit_caps_lines_and_the_run_goes_on() {
    let text = ok_text(&emu_program(
        "ex_loop.s",
        &["--trace", "--trace-limit", "3"],
    ));
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].trim_start().starts_with("1 F"), "{text}");
    assert!(lines[2].trim_start().starts_with("3 F"), "{text}");
    assert_eq!(lines[3], "... (trace truncated at 3 of 22 events)");
    assert_eq!(lines[4], "stopped: THalt at step 22 (21 steps ran)");
    assert!(text.contains("regs: r2=15"));

    let full = ok_text(&emu_program(
        "ex_loop.s",
        &["--trace", "--trace-limit", "22"],
    ));
    assert!(!full.contains("truncated"), "{full}");
    assert!(
        full.lines().nth(21).unwrap().ends_with("stop THalt"),
        "{full}"
    );

    let j = json(&emu_program(
        "ex_loop.s",
        &["--trace", "--trace-limit", "2", "--json"],
    ));
    assert_eq!(j.arr("trace").len(), 2);
    assert!(j.bool("trace_truncated"));
    assert_eq!(j.num("steps"), 21);
    let first = &j.arr("trace")[0];
    assert_eq!(first.num("step"), 1);
    assert_eq!(first.num("pc"), 0);
    assert_eq!(first.str("instr"), "ADDI r1, 5");
    assert_eq!(first.arr("changes"), &[Json::Str("r1: 0 -> 5".into())]);
    assert_eq!(first.get("stop"), &Json::Null);
}

#[test]
fn trace_limit_rejects_bad_values_and_a_missing_trace() {
    rejected(
        &["--trace", "--trace-limit", "0"],
        "ex_loop.s",
        "bad trace limit `0`",
    );
    rejected(
        &["--trace", "--trace-limit", "x"],
        "ex_loop.s",
        "bad trace limit `x`",
    );
    rejected(
        &["--trace", "--trace-limit", "-1"],
        "ex_loop.s",
        "bad trace limit `-1`",
    );
    rejected(
        &["--trace-limit", "2"],
        "ex_loop.s",
        "--trace-limit needs --trace",
    );
    rejected(
        &["--trace", "--trace-limit", "2", "--trace-limit", "3"],
        "ex_loop.s",
        "--trace-limit can only be given once",
    );
    let (_, stderr) = fail_output(
        &Command::new(env!("CARGO_BIN_EXE_recant-emu"))
            .args(["--trace", "--trace-limit"])
            .output()
            .unwrap(),
    );
    assert!(stderr.contains("--trace-limit needs a value"), "{stderr}");
}

#[test]
fn overrides_set_registers_memory_and_input() {
    let args = [
        "--json",
        "--reg",
        "r2=0x10",
        "--reg",
        "r2=-3",
        "--reg",
        "r0=0",
        "--mem",
        "3=7",
        "--mem",
        "0x0=0xFFFF_FFFF",
    ];
    let j = json(&emu_program("op_exch.s", &args));
    assert_eq!(j.num("regs.r1"), 3);
    assert_eq!(j.num("regs.r2"), 7);
    assert_eq!(j.num("mem.0"), -1);
    assert_eq!(j.num("mem.2"), -3);
    assert_eq!(j.num("mem.3"), 99);

    let j = json(&emu_program(
        "op_in_exch.s",
        &[
            "--json",
            "--reg",
            "r0=0",
            "--reg",
            "r4=-2147483648",
            "--reg",
            "r5=0X10",
            "--input",
            "0x10, -1",
        ],
    ));
    assert_eq!(j.num("regs.r1"), 16);
    assert_eq!(j.num("regs.r2"), 15);
    assert_eq!(j.num("regs.r3"), -1);
    assert_eq!(j.num("regs.r4"), -2147483648);
    assert_eq!(j.num("regs.r5"), 16);

    let j = json(&emu_program("op_in_exch.s", &["--json", "--input", ""]));
    assert_eq!(j.str("trap"), "TIn");
    assert_eq!(j.num("steps"), 0);
}

#[test]
fn overrides_apply_to_round_trip_and_debug_scripts() {
    let out = emu_program(
        "op_exch.s",
        &["--round-trip", "--json", "--reg", "r2=-3", "--mem", "3=7"],
    );
    ok_text(&out);
    assert!(json(&out).bool("restored"));

    let dir = ScratchDir::new("rt-dbg-script", &[("debug.cmds", "state\nquit\n")]);
    let script = dir.file("debug.cmds");
    let text = ok_text(&emu_program(
        "op_in_exch.s",
        &[
            "--debug",
            "--script",
            script.to_str().unwrap(),
            "--reg",
            "r5=-2",
            "--input",
            "9",
        ],
    ));
    assert!(text.contains("regs: r5=-2"), "{text}");
    assert!(text.contains("input: 9"), "{text}");
}

#[test]
fn overrides_reject_bad_syntax_and_out_of_range_targets() {
    rejected(&["--reg", "r0=1"], "ex_loop.s", "r0 is hardwired to 0");
    rejected(&["--reg", "R1=1"], "ex_loop.s", "is not a register");
    rejected(&["--reg", "r-1=1"], "ex_loop.s", "is not a register");
    rejected(&["--reg", "1=1"], "ex_loop.s", "is not a register");
    rejected(&["--reg", "r1"], "ex_loop.s", "expected rN=VALUE");
    for bad in ["", "-", "0x", "4294967296", "-2147483649", "+1", "1e3", "x"] {
        rejected(&["--reg", &format!("r1={bad}")], "ex_loop.s", "bad value");
    }
    rejected(&["--mem", "-1=1"], "ex_loop.s", "bad address `-1`");
    rejected(&["--input", "1,,2"], "ex_loop.s", "bad value ``");
    rejected(
        &["--input", "1", "--input", "2"],
        "ex_loop.s",
        "--input can only be given once",
    );

    let (_, stderr) = fail_output(&emu_program("ex_loop.s", &["--reg", "r32=1"]));
    assert!(stderr.contains("the machine has 32 registers"), "{stderr}");
    let (_, stderr) = fail_output(&emu_program("ex_loop.s", &["--mem", "4=1"]));
    assert!(stderr.contains("data memory has 4 words"), "{stderr}");
}

#[test]
fn conflicting_flags_are_rejected() {
    rejected(
        &["--debug", "--json"],
        "ex_loop.s",
        "--debug conflicts with --json",
    );
    rejected(
        &["--debug", "--stats", "--round-trip"],
        "ex_loop.s",
        "--debug conflicts with --round-trip, --stats",
    );
    rejected(
        &["--round-trip", "--check"],
        "ex_loop.s",
        "--check and --round-trip conflict",
    );
    rejected(
        &["--round-trip", "--disasm"],
        "ex_loop.s",
        "--disasm and --round-trip conflict",
    );
    rejected(
        &["--check", "--disasm"],
        "ex_loop.s",
        "--check and --disasm conflict",
    );
    rejected(
        &["--check", "--stats"],
        "ex_loop.s",
        "--check conflicts with --stats",
    );
    rejected(
        &["--disasm", "--trace"],
        "ex_loop.s",
        "--disasm conflicts with --trace",
    );
}

#[test]
fn double_dash_allows_a_file_that_starts_with_a_dash() {
    let dir = ScratchDir::new(
        "rt-dash",
        &[("-dash.s", "        ADDI r1, 2\n        HALT\n")],
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_recant-emu"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let text = ok_text(&run(&["--json", "--", "-dash.s"]));
    assert_eq!(Json::parse(&text).num("regs.r1"), 2);
    let (_, stderr) = fail_output(&run(&["--json", "-dash.s"]));
    assert!(stderr.contains("unexpected argument"), "{stderr}");
}
