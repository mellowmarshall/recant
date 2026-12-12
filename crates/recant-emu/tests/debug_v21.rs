#![doc = "`recant-emu --debug` v21 (#1879): `in`/`rin`, `out`/`rout`, and `ins`/`outs`."]

use std::io::Cursor;
use std::io::Write;
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, Session, Stop, run_command_string, run_commands};
use recant_emu::machine::{Dir, Trap};

const MAIN: &str = "\
.regs 8
.input 11, 22
    ADDI r1, 1
first_in:
    IN_EXCH r2
    ADDI r2, 1
first_out:
    OUT_COMMIT r2
    ADDI r3, 2
mid_burn:
    BURN r3
second_in:
    IN_EXCH r4
second_out:
    OUT_COMMIT r4
done:
    HALT
dead_in:
    IN_EXCH r5
dead_out:
    OUT_COMMIT r5
";

const PLAIN: &str = "\
.regs 8
    ADDI r1, 3
    ADD r2, r1
done:
    HALT
";

const NO_INPUT: &str = "\
.regs 8
    ADDI r1, 1
take:
    IN_EXCH r2
done:
    HALT
";

const MULTI_LABEL: &str = "\
.regs 8
.input 7
alpha:
beta:
    IN_EXCH r1
gamma:
delta:
    OUT_COMMIT r1
    HALT
";

const IN_SITES: &str = "\
pc=1 (first_in) | IN_EXCH r2
pc=6 (second_in) | IN_EXCH r4
pc=9 (dead_in) | IN_EXCH r5
";

const OUT_SITES: &str = "\
pc=3 (first_out) | OUT_COMMIT r2
pc=7 (second_out) | OUT_COMMIT r4
pc=10 (dead_out) | OUT_COMMIT r5
";

fn inline(source: &str, step_limit: u64) -> Session {
    let program = assemble(source).unwrap();
    Session::new(program.machine, program.labels, step_limit)
}

fn ok(session: &mut Session, commands: &str) -> String {
    let mut out = Vec::new();
    run_command_string(session, commands, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn invalid(command: &str) -> String {
    format!("invalid command or arguments for '{command}' (see help)")
}

#[test]
fn in_and_out_navigate_forward_and_skip_other_horizons() {
    let mut session = inline(MAIN, 100);

    let r1 = session.run_to_in();
    assert_eq!(r1.stop, Stop::In(1));
    assert_eq!(r1.steps, 2);
    assert_eq!(session.machine().pc, 2);
    assert_eq!(session.machine().regs[2], 11);

    let r2 = session.run_to_in();
    assert_eq!(r2.stop, Stop::In(6));
    assert_eq!(r2.steps, 5);
    assert_eq!(session.machine().pc, 7);
    assert_eq!(session.machine().regs[4], 22);

    let r3 = session.run_to_in();
    assert_eq!(
        r3.stop,
        Stop::Trap {
            pc: 8,
            trap: Trap::THalt
        }
    );
    assert_eq!(r3.steps, 1);

    let mut out_s = inline(MAIN, 100);
    let o1 = out_s.run_to_out();
    assert_eq!(o1.stop, Stop::Out(3));
    assert_eq!(o1.steps, 4);
    assert_eq!(out_s.machine().pc, 4);
    assert_eq!(out_s.machine().output, vec![12]);

    let o2 = out_s.run_to_out();
    assert_eq!(o2.stop, Stop::Out(7));
    assert_eq!(o2.steps, 4);
    assert_eq!(out_s.machine().pc, 8);
    assert_eq!(out_s.machine().output, vec![12, 22]);

    let o3 = out_s.run_to_out();
    assert_eq!(
        o3.stop,
        Stop::Trap {
            pc: 8,
            trap: Trap::THalt
        }
    );
    assert_eq!(o3.steps, 0);
}

#[test]
fn rin_and_rout_stop_on_matching_horizon_and_trap_on_others() {
    let mut session = inline(MAIN, 100);
    assert_eq!(
        ok(&mut session, "c"),
        "stopped: THalt at pc=8 (done) after 8 steps | machine pc=8 (done)\n"
    );

    let rin_hits_out = session.run_to_rin();
    assert_eq!(
        rin_hits_out.stop,
        Stop::Trap {
            pc: 7,
            trap: Trap::THorizon
        }
    );
    assert_eq!(rin_hits_out.steps, 0);
    assert_eq!(session.machine().pc, 8);

    let rout_hits_out = session.run_to_rout();
    assert_eq!(rout_hits_out.stop, Stop::Out(7));
    assert_eq!(rout_hits_out.steps, 0);
    assert_eq!(session.machine().pc, 8);

    assert_eq!(
        ok(&mut session, "goto 7"),
        "at step 7 | pc=7 (second_out)\n"
    );
    let rin_hits_in = session.run_to_rin();
    assert_eq!(rin_hits_in.stop, Stop::In(6));
    assert_eq!(rin_hits_in.steps, 0);
    assert_eq!(session.machine().pc, 7);

    let rout_hits_in = session.run_to_rout();
    assert_eq!(
        rout_hits_in.stop,
        Stop::Trap {
            pc: 6,
            trap: Trap::THorizon
        }
    );
    assert_eq!(rout_hits_in.steps, 0);

    assert_eq!(ok(&mut session, "goto 6"), "at step 6 | pc=6 (second_in)\n");
    let rin_hits_burn = session.run_to_rin();
    assert_eq!(
        rin_hits_burn.stop,
        Stop::Trap {
            pc: 5,
            trap: Trap::THorizon
        }
    );
    assert_eq!(rin_hits_burn.steps, 0);
    let rout_hits_burn = session.run_to_rout();
    assert_eq!(
        rout_hits_burn.stop,
        Stop::Trap {
            pc: 5,
            trap: Trap::THorizon
        }
    );
    assert_eq!(rout_hits_burn.steps, 0);

    assert_eq!(ok(&mut session, "goto 1"), "at step 1 | pc=1 (first_in)\n");
    let to_start = session.run_to_rin();
    assert_eq!(to_start.stop, Stop::Start);
    assert_eq!(to_start.steps, 1);
    assert_eq!(session.position(), 0);

    let mut plain = inline(PLAIN, 100);
    assert_eq!(
        plain.run_to_in().stop,
        Stop::Trap {
            pc: 2,
            trap: Trap::THalt
        }
    );
    assert_eq!(plain.run_to_rout().stop, Stop::Start);
    assert_eq!(plain.position(), 0);
}

#[test]
fn in_out_respect_step_limit_empty_input_and_preserve_machine_dir() {
    let mut limited = inline(MAIN, 1);
    let report = limited.run_to_in();
    assert_eq!(report.stop, Stop::Limit);
    assert_eq!(report.steps, 1);
    assert_eq!(limited.machine().dir, Dir::Forward);

    let mut empty = inline(NO_INPUT, 100);
    let report = empty.run_to_in();
    assert_eq!(
        report.stop,
        Stop::Trap {
            pc: 1,
            trap: Trap::TIn
        }
    );
    assert_eq!(report.steps, 1);
    assert_eq!(empty.machine().pc, 1);

    let mut backward = inline(MAIN, 100);
    assert_eq!(backward.run_to_out().stop, Stop::Out(3));
    assert_eq!(backward.machine().dir, Dir::Forward);
    assert_eq!(backward.run_to_rout().stop, Stop::Out(3));
    assert_eq!(backward.machine().dir, Dir::Forward);
}

#[test]
fn watchpoints_and_breakpoints_win_over_in_and_out() {
    let mut bp = inline(MAIN, 100);
    assert_eq!(ok(&mut bp, "b 2"), "breakpoint at pc=2\n");
    assert_eq!(ok(&mut bp, "in"), "breakpoint at pc=2 after 2 steps\n");

    let mut bp_out = inline(MAIN, 100);
    assert_eq!(ok(&mut bp_out, "b 4"), "breakpoint at pc=4\n");
    assert_eq!(ok(&mut bp_out, "out"), "breakpoint at pc=4 after 4 steps\n");

    let mut wp = inline(MAIN, 100);
    assert_eq!(ok(&mut wp, "w r2"), "watchpoint 0: r2\n");
    assert_eq!(
        ok(&mut wp, "in"),
        "watchpoint 0 at pc=2 after 2 steps | r2: 0 -> 11\n"
    );

    let mut disabled = inline(MAIN, 100);
    assert_eq!(
        ok(&mut disabled, "b 2; disable b 2"),
        "breakpoint at pc=2\ndisabled breakpoint at pc=2\n"
    );
    assert_eq!(
        ok(&mut disabled, "in"),
        "in at pc=1 (first_in) after 2 steps | machine pc=2\n"
    );
}

#[test]
fn ins_and_outs_list_all_sites_including_multiple_labels_and_empty_programs() {
    let mut session = inline(MAIN, 100);
    assert_eq!(ok(&mut session, "ins"), IN_SITES);
    assert_eq!(ok(&mut session, "outs"), OUT_SITES);

    let mut multi = inline(MULTI_LABEL, 100);
    assert_eq!(ok(&mut multi, "ins"), "pc=0 (alpha, beta) | IN_EXCH r1\n");
    assert_eq!(
        ok(&mut multi, "outs"),
        "pc=1 (delta, gamma) | OUT_COMMIT r1\n"
    );

    let mut plain = inline(PLAIN, 100);
    assert_eq!(ok(&mut plain, "ins"), "no ins\n");
    assert_eq!(ok(&mut plain, "outs"), "no outs\n");

    let mut empty = inline(".regs 8\n", 100);
    assert_eq!(ok(&mut empty, "ins"), "no ins\n");
    assert_eq!(ok(&mut empty, "outs"), "no outs\n");
}

#[test]
fn in_out_repeat_and_set_prev_and_displays_while_ins_outs_only_inspect() {
    let mut session = inline(MAIN, 100);
    assert_eq!(
        ok(&mut session, "display r2"),
        "display 1: r2\n  1: r2 = 0 (0x00000000)\n"
    );
    let mut out = Vec::new();
    let script = "in\n\nout\n\n";
    run_commands(
        &mut session,
        Cursor::new(script.as_bytes()),
        &mut out,
        "tty",
        true,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains(
            "in at pc=1 (first_in) after 2 steps | machine pc=2\ndisplays:\n  1: r2 = 11 (0x0000000b)\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "in at pc=6 (second_in) after 5 steps | machine pc=7 (second_out)\ndisplays:\n  1: r2 = 12 (0x0000000c)\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "out at pc=7 (second_out) after 1 steps | machine pc=8 (done)\ndisplays:\n  1: r2 = 12 (0x0000000c)\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("stopped: THalt at pc=8 (done) after 0 steps | machine pc=8 (done)\n"),
        "{text}"
    );

    let mut inspect = inline(MAIN, 100);
    assert_eq!(
        ok(&mut inspect, "display r2"),
        "display 1: r2\n  1: r2 = 0 (0x00000000)\n"
    );
    let mut out = Vec::new();
    run_commands(
        &mut inspect,
        Cursor::new(b"in\nins\n\nouts\n\n"),
        &mut out,
        "tty",
        true,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        text.matches("pc=1 (first_in) | IN_EXCH r2\n").count(),
        1,
        "{text}"
    );
    assert_eq!(
        text.matches("pc=3 (first_out) | OUT_COMMIT r2\n").count(),
        1,
        "{text}"
    );
    assert!(
        text.contains("in at pc=6 (second_in) after 5 steps"),
        "{text}"
    );

    let mut prev_s = inline(MAIN, 100);
    assert_eq!(
        ok(&mut prev_s, "in"),
        "in at pc=1 (first_in) after 2 steps | machine pc=2\n"
    );
    let diff_before = ok(&mut prev_s, "diff prev");
    let status_before = ok(&mut prev_s, "status");
    assert_eq!(ok(&mut prev_s, "ins"), IN_SITES);
    assert_eq!(ok(&mut prev_s, "outs"), OUT_SITES);
    assert_eq!(ok(&mut prev_s, "diff prev"), diff_before);
    assert_eq!(ok(&mut prev_s, "status"), status_before);
    assert_eq!(ok(&mut prev_s, "goto prev"), "at step 0 | pc=0\n");
}

#[test]
fn invalid_v21_forms_report_errors_without_mutating_state() {
    let mut bad = inline(MAIN, 100);
    assert_eq!(
        ok(&mut bad, "in"),
        "in at pc=1 (first_in) after 2 steps | machine pc=2\n"
    );
    let before_machine = bad.machine().clone();
    let before_status = ok(&mut bad, "status");
    for form in [
        "in 1", "rin 1", "out 1", "rout 1", "ins 1", "outs 1", "in/x", "rin/x", "out/x", "rout/x",
        "ins/x", "outs/x", "IN", "RIN", "OUT", "ROUT", "INS", "OUTS",
    ] {
        let mut out = Vec::new();
        let err = run_command_string(&mut bad, form, &mut out).unwrap_err();
        let name = form.split(' ').next().unwrap();
        assert_eq!(err, format!("--commands:1: {}", invalid(name)));
        assert!(out.is_empty(), "{form}");
    }
    assert_eq!(bad.machine(), &before_machine);
    assert_eq!(ok(&mut bad, "status"), before_status);
}

#[test]
fn help_documents_v21_commands_in_aligned_columns() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    assert_eq!(rows.len(), 77);
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for (name, text) in [
        ("in", "continue forward until an IN_EXCH completes"),
        ("rin", "continue backward to an IN_EXCH horizon"),
        ("out", "continue forward until an OUT_COMMIT completes"),
        ("rout", "continue backward to an OUT_COMMIT horizon"),
        (
            "ins",
            "list every IN_EXCH in the program by PC with its labels",
        ),
        (
            "outs",
            "list every OUT_COMMIT in the program by PC with its labels",
        ),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert_eq!(&row[column..], text, "{row}");
    }
    for row in &rows {
        assert!(row.len() > column, "{row}");
        assert!(row[..column].ends_with(' '), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    let names: Vec<_> = rows.iter().map(|row| row[..column].trim_end()).collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    assert_eq!(at("in"), at("rhorizon") + 1);
    assert_eq!(at("rin"), at("in") + 1);
    assert_eq!(at("out"), at("rin") + 1);
    assert_eq!(at("rout"), at("out") + 1);
    assert_eq!(names[at("rout") + 1], "until PC|LABEL | if COND");
    assert_eq!(at("ins"), at("horizons") + 1);
    assert_eq!(at("outs"), at("ins") + 1);
    assert_eq!(names[at("outs") + 1], "find MNEMONIC|rN");
    for sentence in [
        "in and rin stop at an IN_EXCH word (forward after it completes, backward at its THorizon boundary).\n",
        "out and rout stop at an OUT_COMMIT word (forward after it completes, backward at its THorizon boundary).\n",
        "Each is a stop, repeats on an empty line in a terminal and sets the state that diff prev and goto prev\n",
        "use. A watchpoint or breakpoint hit wins over an in or out stop on the same step.\n",
        "ins lists every IN_EXCH in the program by PC, reached or not, and only inspects.\n",
        "outs lists every OUT_COMMIT in the program by PC, reached or not, and only inspects.",
    ] {
        assert!(paragraphs[1].contains(sentence), "{sentence}");
    }
    assert!(paragraphs[1].ends_with("reached or not, and only inspects."));
    assert_eq!(ok(&mut inline(PLAIN, 100), "help"), HELP);
}

fn emu(args: &[&str], program: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(program.as_bytes()).unwrap();
    drop(pipe);
    child.wait_with_output().unwrap()
}

#[test]
fn cli_commands_report_v21_errors() {
    for command in [
        "in 1", "rin 1", "out 1", "rout 1", "ins 1", "outs 1", "in/x", "out/x", "ins/x", "outs/x",
        "IN", "OUT", "INS", "OUTS",
    ] {
        let output = emu(&["--debug", "--commands", &format!("in; {command}")], MAIN);
        assert!(!output.status.success(), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "in at pc=1 (first_in) after 2 steps | machine pc=2\n",
            "{command}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let name = command.split(' ').next().unwrap();
        let expected = format!("--commands:2: {}\n", invalid(name));
        assert!(stderr.ends_with(&expected), "{command}: {stderr}");
    }
}

#[doc = "Fresh scratch directory created exclusively for one test and removed on drop."]
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn create(prefix: &str) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for attempt in 0..1024u32 {
            let path = base.join(format!("{prefix}-{pid}-{attempt}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    panic!(
                        "failed to create scratch directory {}: {error}",
                        path.display()
                    )
                }
            }
        }
        panic!("exhausted scratch directory names for {prefix}-{pid}");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_piped_session_runs_in_rin_out_rout_ins_and_outs() {
    let dir = TempDir::create("recant-debug-v21");
    let created = dir.0.clone();
    let path = dir.0.join("program.s");
    std::fs::write(&path, MAIN).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"ins\nouts\nin\nout\nrout\nc\nrin\nOUTS\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        format!(
            "{IN_SITES}\
             {OUT_SITES}\
             in at pc=1 (first_in) after 2 steps | machine pc=2\n\
             out at pc=3 (first_out) after 2 steps | machine pc=4\n\
             out at pc=3 (first_out) after 0 steps | machine pc=4\n\
             stopped: THalt at pc=8 (done) after 4 steps | machine pc=8 (done)\n\
             stopped: THorizon at pc=7 (second_out) after 0 steps | machine pc=8 (done)\n"
        )
    );
    assert!(stderr.ends_with(&format!(":8: {}\n", invalid("OUTS"))));
    drop(dir);
    assert!(!created.exists());
}
