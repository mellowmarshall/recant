use crate::cli_harness::{
    ScratchDir, assert_lines, emu_file, emu_in, emu_program, emu_stdin, fail_output, ok_text,
    programs_dir,
};

const HORIZON: &str = "\
        ADDI r2, 1
        ADDI r2, 1
        ADDI r2, 1
        ADDI r1, 77
        BURN r1
        ADDI r2, 1
        ADDI r2, 1
        HALT
";

const SMALL: &str = "\
.regs 8
        ADDI r1, 1
one:    ADDI r1, 1
        PARK r7
last:   HALT
";

const STREAMS: &str = "\
.input 0xffffffff, 10, 0
start:  IN_EXCH r1
        OUT_COMMIT r1
        IN_EXCH r2
        OUT_COMMIT r2
        HALT
";

#[test]
fn cli_script_runs_marks_goto_prev_status_and_reports_line_errors() {
    let dir = ScratchDir::new(
        "dbg-dispatch-script",
        &[
            ("horizon.s", HORIZON),
            (
                "v10.cmds",
                "labels\ndisplay r2\ns 7\nsteps 3\ngoto 4\ngoto init\nstatus\n\
                 steps 10\ngoto prev\nmark end\ndiff init @end\ndiff @end init\nregs/x\nmem/x\n",
            ),
            ("bad.cmds", "s\nstatus\nmem/xx 0\n"),
        ],
    );
    let program = dir.file("horizon.s");
    let script = dir.file("v10.cmds");
    let text = ok_text(&emu_file(&["--script", script.to_str().unwrap()], &program));
    assert!(text.starts_with("no labels\n"), "{text}");
    assert_lines(
        &text,
        &[
            "step limit: 3",
            "step limit reached after 0 steps at pc=7",
            "at step 0 | pc=0",
            "position: step 0 | F pc=0 | ADDI r2, 1",
            "previous: step 7 | pc=7",
            "marked end at step 7 | pc=7",
            "pc: 0 -> 7",
            "r2: 0 -> 5",
            "pc: 7 -> 0",
            "r2: 5 -> 0",
            "r0=0x00000000",
            "mem[0]=0x00000000",
        ],
    );
    let bad = dir.file("bad.cmds");
    let (_, stderr) = fail_output(&emu_file(&["--script", bad.to_str().unwrap()], &program));
    assert!(
        stderr.contains("bad.cmds:3: invalid mem format '/xx': expected /x, /u, /d or /b"),
        "{stderr}"
    );
}

#[test]
fn cli_piped_session_runs_interactive_debug_and_stops_on_error() {
    let dir = ScratchDir::new("dbg-dispatch-pipe", &[("small.s", SMALL)]);
    let path = dir.file("small.s");
    let path_str = path.to_str().unwrap();
    let out = emu_in(
        None,
        &["--debug", path_str],
        b"b one\ndisable breaks\nc\nflags r7\nenable all\nrc\nc\nflags r8\nc\n",
    );
    let (stdout, stderr) = fail_output(&out);
    assert_eq!(
        stdout,
        "breakpoint at pc=1 (one)\n\
         disabled 1 breakpoint\n\
         stopped: THalt at pc=3 (last) after 3 steps | machine pc=3 (last)\n\
         park[r7]=Peak\n\
         enabled 1 breakpoint, 0 watchpoints, 0 displays\n\
         breakpoint at pc=1 (one) after 2 steps\n\
         stopped: THalt at pc=3 (last) after 2 steps | machine pc=3 (last)\n"
    );
    assert!(
        stderr.ends_with(":8: register r8 is outside the register file (0..8)\n"),
        "{stderr}"
    );

    let piped = ok_text(&emu_in(
        None,
        &["--debug", path_str],
        b"display/x r1\ns\n\nc\nundisplay 1\nsb\ndisplays\nprint/b r1\n",
    ));
    assert_lines(
        &piped,
        &[
            "display 1: /x r1",
            "stepped 1 at pc=1 (one)",
            "  1: r1 = 0x00000001",
            "stopped: THalt at pc=3 (last) after 2 steps | machine pc=3 (last)",
            "removed display 1: /x r1",
            "no displays",
            "r1 = 0b00000000000000000000000000000010",
        ],
    );
}

#[test]
fn cli_commands_handle_negative_steps_and_input_overrides() {
    let backward = ok_text(&emu_program(
        "trap_halt.s",
        &[
            "--commands",
            "sb; mark neg; s 2; goto @neg; where; diff prev",
        ],
    ));
    assert!(backward.contains("marked neg at step -1 | "), "{backward}");
    assert!(backward.contains("\nat step -1 | "), "{backward}");
    assert!(backward.contains("\nstep -1 | "), "{backward}");

    let replaced = ok_text(&emu_stdin(
        &["--commands", "io/x; io", "--input", "0xffffffff,7"],
        STREAMS,
    ));
    assert_eq!(
        replaced,
        "input (2): 0xffffffff, 0x00000007\noutput (0): (empty)\n\
         input (2): -1, 7\noutput (0): (empty)\n"
    );
    let emptied = ok_text(&emu_stdin(&["--commands", "io", "--input", ""], STREAMS));
    assert_eq!(emptied, "input (0): (empty)\noutput (0): (empty)\n");
}

#[test]
fn cli_commands_handle_atomic_goto_replay_across_horizon() {
    let burn_file = programs_dir().join("op_burn.s");
    let burn_path = burn_file.to_str().unwrap();
    let atomic = ok_text(&emu_in(
        None,
        &["--steps", "2", "--debug", burn_path],
        b"s\ns\ns\ngoto 1\nwhere\nstats\n",
    ));
    assert!(
        atomic.ends_with(
            "step limit reached after 0 steps at pc=3\nstep 3 | F pc=3 | HALT\n\
             forward steps: 3\nbackward steps: 0\nexecuted steps: 3\n\
             ops: alu=2 shift=0 branch=0 memory=0 swap=0 park=0 io=0 burn=1 control=0\n"
        ),
        "{atomic}"
    );
    let replay = ok_text(&emu_in(
        None,
        &["--steps", "3", "--debug", burn_path],
        b"s\ns\ns\ngoto 1\nwhere\n",
    ));
    assert!(
        replay.ends_with("at step 1 | pc=1\nstep 1 | F pc=1 | BURN r1\n"),
        "{replay}"
    );
}
