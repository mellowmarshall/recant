use std::process::{Command, Output};

use crate::cli_harness::{ScratchDir, assert_lines, emu_in, emu_program, ok_text, programs_dir};

fn pipe(program: &str, args: &[&str], input: &str) -> Output {
    let path = programs_dir().join(program);
    let path = path.to_str().unwrap();
    let mut full: Vec<&str> = Vec::with_capacity(args.len() + 1);
    full.extend_from_slice(args);
    full.push(path);
    emu_in(None, &full, input.as_bytes())
}

#[test]
fn cli_script_resolves_breakpoints_both_ways_and_skips_the_starting_breakpoint() {
    let dir = ScratchDir::new(
        "dbg-script-bp",
        &[(
            "cmds.txt",
            "b 0\nb top\nbl\nstep 21\ndisasm 1\ndb top\ncont\nrc\ndelete 0\nbreaks\nquit\nignored\n",
        )],
    );
    let script = dir.file("cmds.txt");
    let out = emu_program(
        "ex_loop.s",
        &["--debug", "--script", script.to_str().unwrap()],
    );
    let output = ok_text(&out);
    assert_lines(
        &output,
        &[
            "breakpoint at pc=1 (top) after 1 steps",
            "  top:",
            "> 1: CBNZ r2, -3",
            "stopped: THalt at pc=5 after 20 steps | machine pc=5",
            "breakpoint at pc=0 after 21 steps",
            "no breakpoints",
        ],
    );

    let out = pipe(
        "ex_loop.s",
        &["--debug"],
        "s 21\nbreak back\nb 0x1\nrcont\nsb 21\ndb back\ndb 1\nrc\nstate\nq\n",
    );
    let output = ok_text(&out);
    assert_lines(
        &output,
        &[
            "breakpoint at pc=4 (back) after 1 steps",
            "breakpoint at pc=1 (top) after 3 steps",
            "start reached after 17 steps at pc=0",
            "pc=0 br=0 dir=fwd",
        ],
    );
}

#[test]
fn cli_pipe_inspects_watches_step_diffs_and_reset() {
    let out = pipe(
        "op_exch.s",
        &["--debug"],
        "w r2\nwatch mem[0x2]\nwl\ns\nregs\nmem 2 1\nmem 3\nsb\nstate\ns\nreset\nwatches\ndw 0\nunwatch 0\nwl\nq\n",
    );
    let output = ok_text(&out);
    assert_lines(
        &output,
        &[
            "F pc=0 EXCH r2, [r1] | pc=1 | r2: 5 -> 99 | mem[2]: 99 -> 5",
            "watchpoint 1 at pc=1 after 1 steps | mem[2]: 99 -> 5",
            "B pc=0 EXCH r2, [r1] | pc=0 | r2: 99 -> 5 | mem[2]: 5 -> 99",
            "watchpoint 0 at pc=0 after 1 steps | r2: 99 -> 5",
            "r31=0",
            "mem[2]=5",
            "mem[3]=0",
            "pc=0 br=0 dir=fwd",
            "reset to pc=0",
            "removed watchpoint 0: r2",
            "removed watchpoint 0: mem[2]",
            "no watchpoints",
        ],
    );
    assert_eq!(output.matches("watchpoint 1: mem[2]").count(), 3);
    assert!(!output.contains("recant-emu> "));

    let out = pipe(
        "op_parkz.s",
        &["--debug"],
        "w park[r3]\nc\nflags\nrc\nhelp\n",
    );
    let output = ok_text(&out);
    assert!(output.contains("park[r3]: Live -> NullZero"));
    assert!(output.contains("park[r3]=NullZero"));
    assert!(output.contains("park[r3]: NullZero -> Live"));
    assert!(output.contains("sb, step-back [N]"));
}

#[test]
fn cli_reports_horizon_limit_and_script_implies_debug() {
    let dir = ScratchDir::new(
        "dbg-script-hz",
        &[("cmds.txt", "step 5\ncont\nrcont\nsb\nstate\nq\n")],
    );
    let script = dir.file("cmds.txt");
    let out = emu_program(
        "op_out_commit.s",
        &["--script", script.to_str().unwrap(), "--steps", "4"],
    );
    let output = ok_text(&out);
    assert_lines(
        &output,
        &[
            "step limit reached after 4 steps at pc=4",
            "stopped: THalt at pc=5 after 1 steps | machine pc=5",
            "stopped: THorizon at pc=3 after 1 steps | machine pc=4",
            "B pc=3 OUT_COMMIT r1 | THorizon",
            "stopped: THorizon at pc=3 after 0 steps | machine pc=4",
            "output: 3 7",
        ],
    );
}

#[test]
fn cli_rejects_bad_options_and_reports_batch_command_source_and_line() {
    for flag in ["--check", "--disasm", "--trace", "--backward"] {
        let output = emu_program("ex_loop.s", &["--debug", flag]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--debug conflicts"));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(["--debug", "--script"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--script needs a file"));

    let dir = ScratchDir::new(
        "dbg-script-bad",
        &[("bad.txt", "# line 1\nb absent\nstate\n")],
    );
    let script = dir.file("bad.txt");
    let path = script.to_str().unwrap();
    let output = emu_program("ex_loop.s", &["--script", path]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&format!("{path}:2: unknown label")));

    for (command, message) in [
        ("wake", "invalid command or arguments"),
        ("s -2", "invalid step count"),
        ("mem 0 9", "memory range is out of bounds"),
        ("break 22", "PC 22 is outside program memory"),
        ("watch mem[9]", "mem[9] is outside the machine's state"),
        ("watch park[r32]", "expected a register"),
        ("unwatch 9", "no watchpoint 9"),
    ] {
        let output = pipe("ex_loop.s", &["--debug"], &format!("\n{command}\nstate\n"));
        assert!(!output.status.success(), "{command}");
        assert!(output.stdout.is_empty(), "{command}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains(&format!("stdin:2: {message}")),
            "{command}: {error}"
        );
    }
}
