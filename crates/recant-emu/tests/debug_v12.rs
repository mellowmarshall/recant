#![doc = "Debugger v12 tests: the ios, branches and halts site lists and the target-centered disasm."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, Session, run_command_string, run_commands};
use recant_emu::machine::Machine;

const PLAIN: &str = "\
        ADDI r2, 1
        ADDI r2, 1
";

const STREAMS: &str = "\
.input 0xffffffff, 10, 0
start:  IN_EXCH r1
        OUT_COMMIT r1
        IN_EXCH r2
        OUT_COMMIT r2
        HALT
";

const SITES: &str = "\
        ADDI r1, 2
top:    BNZ r1, mid
        IN_EXCH r2
mid:
join:   CBNZ r1, top
        BGTZ r1, far
        OUT_COMMIT r2
far:    CBGTZ r1, join
        BRA end
        HALT
end:    CBRA far
        SWAPBR r3
last:   HALT
        .word 0x6cc00000
";

const IOS: &str = "\
pc=2 | IN_EXCH r2
pc=5 | OUT_COMMIT r2
";

const BRANCHES: &str = "\
pc=1 (top) | BNZ r1, 2
pc=3 (join, mid) | CBNZ r1, 2
pc=4 | BGTZ r1, 2
pc=6 (far) | CBGTZ r1, 3
pc=7 | BRA 2
pc=9 (end) | CBRA 3
pc=10 | SWAPBR r3
";

const HALTS: &str = "\
pc=8 | HALT
pc=11 (last) | HALT
";

const AT_START: &str = "\
> 0: ADDI r1, 2
  top:
  1: BNZ r1, 2
  2: IN_EXCH r2
  join: mid:
  3: CBNZ r1, 2
  4: BGTZ r1, 2
";

const AT_START_1: &str = "\
> 0: ADDI r1, 2
  top:
  1: BNZ r1, 2
";

const AROUND_LAST: &str = "  7: BRA 2
  8: HALT
  end:
  9: CBRA 3
  10: SWAPBR r3
  last:
  11: HALT
  12: BURN r6
";

const AROUND_6: &str = "  2: IN_EXCH r2
  join: mid:
  3: CBNZ r1, 2
  4: BGTZ r1, 2
  5: OUT_COMMIT r2
  far:
  6: CBGTZ r1, 3
  7: BRA 2
  8: HALT
  end:
  9: CBRA 3
  10: SWAPBR r3
";

const AROUND_END: &str = "  5: OUT_COMMIT r2
  far:
  6: CBGTZ r1, 3
  7: BRA 2
  8: HALT
  end:
  9: CBRA 3
  10: SWAPBR r3
  last:
  11: HALT
  12: BURN r6
";

const FAR_1: &str = "  5: OUT_COMMIT r2
  far:
  6: CBGTZ r1, 3
  7: BRA 2
";

const THREE_1: &str = "  2: IN_EXCH r2
  join: mid:
  3: CBNZ r1, 2
  4: BGTZ r1, 2
";

const ELEVEN_1: &str = "  10: SWAPBR r3
  last:
  11: HALT
  12: BURN r6
";

const LIVE_MID_1: &str = "  2: IN_EXCH r2
  join: mid:
> 3: CBNZ r1, 2
  4: BGTZ r1, 2
";

fn inline(source: &str, max_steps: u64) -> Session {
    Session::from_program(assemble(source).unwrap(), max_steps)
}

fn run(session: &mut Session, commands: &str) -> Result<String, String> {
    let mut out = Vec::new();
    run_command_string(session, commands, &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

fn ok(session: &mut Session, commands: &str) -> String {
    run(session, commands).unwrap_or_else(|error| panic!("{commands}: {error}"))
}

fn err(session: &mut Session, commands: &str) -> String {
    let error = run(session, commands).expect_err(commands);
    error.strip_prefix("--commands:1: ").unwrap().to_string()
}

fn snapshot(session: &Session) -> (Machine, i128) {
    (session.machine().clone(), session.position())
}

fn observed(session: &mut Session) -> ((Machine, i128), String, String) {
    (
        snapshot(session),
        ok(session, "status"),
        ok(session, "diff prev"),
    )
}

fn interactive(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "stdin", true).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn ios_lists_in_and_out_words_in_pc_order_with_labels() {
    assert_eq!(ok(&mut inline(SITES, 100), "ios"), IOS);
    assert_eq!(
        ok(&mut inline(STREAMS, 100), "ios"),
        "pc=0 (start) | IN_EXCH r1\n\
         pc=1 | OUT_COMMIT r1\n\
         pc=2 | IN_EXCH r2\n\
         pc=3 | OUT_COMMIT r2\n"
    );
    assert_eq!(ok(&mut inline(PLAIN, 100), "ios"), "no io\n");
}

#[test]
fn ios_does_not_collide_with_io() {
    let mut s = inline(STREAMS, 100);
    let streams = "input (3): -1, 10, 0\noutput (0): (empty)\n";
    assert_eq!(ok(&mut s, "io"), streams);
    assert_eq!(
        ok(&mut s, "io/x"),
        "input (3): 0xffffffff, 0x0000000a, 0x00000000\noutput (0): (empty)\n"
    );
    let listed = ok(&mut s, "ios");
    assert!(
        listed.starts_with("pc=0 (start) | IN_EXCH r1\n"),
        "{listed}"
    );
    assert!(!listed.contains("input ("), "{listed}");
    assert_eq!(ok(&mut s, "ios; io"), format!("{listed}{streams}"));
    assert_eq!(
        err(&mut s, "ios/x"),
        "invalid command or arguments for 'ios/x' (see help)"
    );
    assert_eq!(
        err(&mut s, "io/z"),
        "invalid io format '/z': expected /x, /u, /d or /b"
    );
}

#[test]
fn branches_lists_all_seven_opcodes_in_pc_order_with_labels() {
    let mut s = inline(SITES, 100);
    assert_eq!(ok(&mut s, "branches"), BRANCHES);
    ok(&mut s, "s 3");
    assert_eq!(ok(&mut s, "branches"), BRANCHES);
    assert_eq!(ok(&mut inline(PLAIN, 100), "branches"), "no branches\n");
    assert_eq!(ok(&mut inline(STREAMS, 100), "branches"), "no branches\n");
}

#[test]
fn halts_lists_every_halt_with_labels() {
    assert_eq!(ok(&mut inline(SITES, 100), "halts"), HALTS);
    assert_eq!(ok(&mut inline(STREAMS, 100), "halts"), "pc=4 | HALT\n");
    assert_eq!(ok(&mut inline(PLAIN, 100), "halts"), "no halts\n");
}

#[test]
fn disasm_without_a_target_follows_the_live_pc() {
    let mut s = inline(SITES, 100);
    assert_eq!(ok(&mut s, "disasm"), AT_START);
    assert_eq!(ok(&mut s, "disasm 1"), AT_START_1);
    assert_eq!(ok(&mut s, "disasm 0"), "> 0: ADDI r1, 2\n");
    ok(&mut s, "s 2");
    assert_eq!(ok(&mut s, "disasm 1"), LIVE_MID_1);
    let mut off = inline(PLAIN, 100);
    ok(&mut off, "s 2");
    assert_eq!(
        ok(&mut off, "disasm"),
        "pc=2 is outside program memory\n  0: ADDI r2, 1\n  1: ADDI r2, 1\n"
    );
    assert_eq!(ok(&mut off, "disasm 0"), "pc=2 is outside program memory\n");
    assert_eq!(ok(&mut off, "disasm @1 0"), "  1: ADDI r2, 1\n");
}

#[test]
fn disasm_centers_on_a_label_or_pc() {
    let mut s = inline(SITES, 100);
    for (command, expected) in [
        ("disasm last", AROUND_LAST),
        ("disasm @last", AROUND_LAST),
        ("disasm @11", AROUND_LAST),
        ("disasm @6", AROUND_6),
        ("disasm far", AROUND_6),
        ("disasm @end", AROUND_END),
        ("disasm far 1", FAR_1),
        ("disasm @far 1", FAR_1),
        ("disasm 6 1", FAR_1),
        ("disasm 3 1", THREE_1),
        ("disasm mid 1", THREE_1),
        ("disasm 0xb 1", ELEVEN_1),
        ("disasm @0xb 1", ELEVEN_1),
        ("disasm @11 1", ELEVEN_1),
        ("disasm @0 1", AT_START_1),
        ("disasm 0 1", AT_START_1),
        ("disasm @0", AT_START),
        ("disasm @12 0", "  12: BURN r6\n"),
    ] {
        assert_eq!(ok(&mut s, command), expected, "{command}");
    }
}

#[test]
fn disasm_marks_only_the_live_pc() {
    let mut s = inline(SITES, 100);
    for command in ["disasm last", "disasm @6", "disasm @end", "disasm 3 1"] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains('>'), "{command}: {shown}");
    }
    ok(&mut s, "s 2");
    assert_eq!(s.machine().pc, 3);
    assert_eq!(ok(&mut s, "disasm mid 1"), LIVE_MID_1);
    assert_eq!(ok(&mut s, "disasm @3 1"), LIVE_MID_1);
    assert_eq!(
        ok(&mut s, "disasm 4 1"),
        LIVE_MID_1.replace("  2: IN_EXCH r2\n", "") + "  5: OUT_COMMIT r2\n"
    );
    let wide = ok(&mut s, "disasm far");
    assert_eq!(wide, AROUND_6.replace("  3: CBNZ", "> 3: CBNZ"));
    assert_eq!(wide.matches('>').count(), 1, "{wide}");
    for command in ["disasm last", "disasm @12 0", "disasm @end 2", "disasm 0 1"] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains('>'), "{command}: {shown}");
    }
    assert_eq!(ok(&mut s, "disasm last"), AROUND_LAST);
}

#[test]
fn site_lists_and_disasm_reject_bad_forms_and_keep_the_previous_state() {
    let mut s = inline(SITES, 100);
    ok(&mut s, "s 2");
    let before = observed(&mut s);
    let usage = |name: &str| format!("invalid command or arguments for '{name}' (see help)");
    let outside = |pc: u32| format!("PC {pc} is outside program memory");
    let after_at = "expected PC or label after '@'".to_string();
    for (command, message) in [
        ("disasm @999", outside(999)),
        ("disasm 999 1", outside(999)),
        ("disasm @13", outside(13)),
        ("disasm 13 0", outside(13)),
        ("disasm nope 1", "unknown label `nope`".to_string()),
        ("disasm @nope", "unknown label `nope`".to_string()),
        ("disasm @", after_at.clone()),
        ("disasm @ 1", after_at),
        ("disasm 0 nope", "invalid window 'nope'".to_string()),
        ("disasm last -1", "invalid window '-1'".to_string()),
        ("disasm foo", "invalid window 'foo'".to_string()),
        ("disasm -1", "invalid window '-1'".to_string()),
        ("disasm 0 1 2", usage("disasm")),
        ("disasm @0 1 2", usage("disasm")),
        ("disasm/x", usage("disasm/x")),
        ("disasm/x last", usage("disasm/x")),
        ("ios/x", usage("ios/x")),
        ("ios/", usage("ios/")),
        ("branches/x", usage("branches/x")),
        ("halts/x", usage("halts/x")),
        ("ios 1", usage("ios")),
        ("branches 1", usage("branches")),
        ("branches top", usage("branches")),
        ("halts 1", usage("halts")),
        ("halts a b", usage("halts")),
        ("IOS", usage("IOS")),
        ("BRANCHES", usage("BRANCHES")),
        ("HALTS", usage("HALTS")),
        ("DISASM", usage("DISASM")),
        ("Disasm last", usage("Disasm")),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(SITES, 100);
    let text = interactive(&mut failing, "s\ndisasm @999\n\nios 1\n\nhalts/x\n\n");
    assert_eq!(failing.position(), 4);
    for message in [outside(999), usage("ios"), usage("halts/x")] {
        assert!(text.contains(&format!("error: {message}\n")), "{text}");
    }
}

#[test]
fn site_lists_and_disasm_only_inspect() {
    for source in [SITES, STREAMS] {
        let mut s = inline(source, 100);
        ok(&mut s, "display r1; display/x r2; s 2");
        let before = observed(&mut s);
        for command in [
            "ios",
            "branches",
            "halts",
            "disasm",
            "disasm 1",
            "disasm @0",
            "disasm @4 1",
            "disasm 4 0",
        ] {
            let shown = ok(&mut s, command);
            assert!(!shown.contains("displays:\n"), "{command}: {shown}");
            assert!(!shown.contains("r1 = "), "{command}: {shown}");
            assert_eq!(observed(&mut s), before, "{command}");
        }
    }
    let mut s = inline(SITES, 100);
    ok(&mut s, "s 2");
    let before = observed(&mut s);
    for command in ["disasm last", "disasm far 1", "disasm @end"] {
        ok(&mut s, command);
        assert_eq!(observed(&mut s), before, "{command}");
    }
    assert_eq!(s.totals().executed(), 2);
    assert!(
        before.1.contains("previous: step 0 | pc=0\n"),
        "{}",
        before.1
    );
}

#[test]
fn site_lists_and_disasm_do_not_repeat_on_an_empty_line() {
    let script = "ios\n\nbranches\n\nhalts\n\ndisasm @last 0\n\ndisasm far 1\n\n";
    let once = |text: &str| {
        for line in [
            "pc=2 | IN_EXCH r2\n",
            "pc=7 | BRA 2\n",
            "pc=8 | HALT\n",
            "  11: HALT\n",
            " 6: CBGTZ r1, 3\n",
        ] {
            assert_eq!(text.matches(line).count(), 1, "{line}: {text}");
        }
    };
    let mut alone = inline(SITES, 100);
    once(&interactive(&mut alone, script));
    assert_eq!(alone.position(), 0);
    let mut stepped = inline(SITES, 100);
    let text = interactive(&mut stepped, &format!("s\n{script}"));
    assert_eq!(stepped.position(), 4);
    once(&text);
    assert_eq!(text.matches("stepped 1 at ").count(), 4, "{text}");
    assert_eq!(text.matches("stopped: TCome at ").count(), 2, "{text}");
}

#[test]
fn help_documents_v12_commands_in_aligned_columns() {
    let rows: Vec<_> = HELP.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for row in &rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    for (name, text) in [
        ("ios", "list every IN_EXCH and OUT_COMMIT in the program"),
        (
            "branches",
            "list every BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA and SWAPBR in the program",
        ),
        ("halts", "list every HALT in the program"),
        (
            "disasm [[@]PC|LABEL] [WINDOW]",
            "show words within WINDOW (default 4) of the PC, or of @PC, LABEL or PC WINDOW",
        ),
        ("burns", "list every BURN in the program"),
        ("io[/x|u|d|b]", "show the remaining input and the output"),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert!(row[column..].starts_with(text), "{row}");
    }
    for sentence in [
        "labels, status, regs and mem only inspect: they are not stops and do not change the previous state.",
        "burns, parks and io only inspect in the same way.",
        "ios, branches and halts list every matching program word by PC, reached or not, and only inspect.",
        "disasm N alone uses N as the WINDOW: write @N, or give a WINDOW, to center on PC N.",
    ] {
        assert!(HELP.contains(sentence), "{sentence}");
    }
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

fn emu_ok(args: &[&str], program: &str) -> String {
    let output = emu(args, program);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && stderr.is_empty(), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cli_commands_run_site_lists_and_disasm_on_a_stdin_program() {
    let commands = "ios; branches; halts; disasm 1; disasm last; disasm @6; disasm far 1; \
                    disasm 0xb 1; s 2; disasm mid 1; disasm @end; where";
    let out = emu_ok(&["--debug", "--commands", commands], SITES);
    let expected = format!(
        "{IOS}{BRANCHES}{HALTS}{AT_START_1}{AROUND_LAST}{AROUND_6}{FAR_1}{ELEVEN_1}\
         F pc=0 ADDI r1, 2 | pc=1 | r1: 0 -> 2\n\
         F pc=1 BNZ r1, 2 | pc=3 | br: 0 -> 2\n\
         stepped 2 at pc=3 (join, mid)\n\
         {LIVE_MID_1}{AROUND_END}\
         step 2 | F pc=3 (join, mid) | CBNZ r1, 2\n"
    );
    assert_eq!(out, expected);
    assert_eq!(
        emu_ok(&["--debug", "--commands", "ios; branches; halts"], PLAIN),
        "no io\nno branches\nno halts\n"
    );
}

#[test]
fn cli_commands_report_site_list_and_disasm_errors() {
    for (commands, message) in [
        ("disasm @999", "PC 999 is outside program memory"),
        ("disasm nope 1", "unknown label `nope`"),
        ("disasm @", "expected PC or label after '@'"),
        ("disasm 0 nope", "invalid window 'nope'"),
        (
            "disasm 0 1 2",
            "invalid command or arguments for 'disasm' (see help)",
        ),
        (
            "branches/x",
            "invalid command or arguments for 'branches/x' (see help)",
        ),
        (
            "HALTS",
            "invalid command or arguments for 'HALTS' (see help)",
        ),
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("ios; {commands}")],
            SITES,
        );
        assert!(!output.status.success(), "{commands}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), IOS, "{commands}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let expected = format!("--commands:2: {message}\n");
        assert!(stderr.ends_with(&expected), "{commands}: {stderr}");
    }
}
