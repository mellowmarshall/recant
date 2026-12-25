use std::process::Command;

use recant_emu::debug::HELP;

use crate::cli_harness::{assert_lines, emu_pipe, emu_program, emu_stdin, fail_output, ok_text};
use crate::debug_harness::{inline, invalid, ok};

const FAMILY_ALL: &str = "\
.mem 4
.data 0, 7, 9
.input 11
.reg r1, 3
.reg r2, 5
        ADDI r6, 1
br:     BNZ r1, join
        HALT
join:   CBNZ r1, br
ex:     EXCH r2, [r0]
sw:     SWAP r1, r2
sl:     SLLX r3, r1, 1
take:   IN_EXCH r4
emit:   OUT_COMMIT r4
erase:  BURN r6
last:   HALT
";

#[test]
fn help_lists_all_debugger_commands_aligned() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    assert_eq!(rows.len(), 77);
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for row in &rows {
        assert!(row.len() > column, "{row}");
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    for (name, text) in [
        ("burn", "continue forward until a BURN completes"),
        ("rburn", "continue backward to the BURN horizon"),
        (
            "park",
            "continue forward until a PARK, WAKE, PARKZ or WAKEZ completes",
        ),
        ("rpark", "continue backward until one of those is undone"),
        (
            "branch",
            "continue forward until a BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA or SWAPBR completes",
        ),
        (
            "rbranch",
            "continue backward until a BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA or SWAPBR is undone",
        ),
        ("memory", "continue forward until an EXCH or MXOR completes"),
        (
            "rmemory",
            "continue backward until an EXCH or MXOR is undone",
        ),
        ("swap", "continue forward until a SWAP or CSWAP completes"),
        ("rswap", "continue backward until a SWAP or CSWAP is undone"),
        (
            "shift",
            "continue forward until a SLLX, SRLX, ROTL or ROTR completes",
        ),
        (
            "rshift",
            "continue backward until a SLLX, SRLX, ROTL or ROTR is undone",
        ),
        (
            "alu",
            "continue forward until an ALU word (ADD..SLTUX) completes",
        ),
        (
            "ralu",
            "continue backward until an ALU word (ADD..SLTUX) is undone",
        ),
        (
            "horizon",
            "continue forward until a BURN, IN_EXCH or OUT_COMMIT completes",
        ),
        (
            "rhorizon",
            "continue backward to a BURN, IN_EXCH or OUT_COMMIT horizon",
        ),
        ("in", "continue forward until an IN_EXCH completes"),
        ("rin", "continue backward to an IN_EXCH horizon"),
        ("out", "continue forward until an OUT_COMMIT completes"),
        ("rout", "continue backward to an OUT_COMMIT horizon"),
        (
            "until PC|LABEL | if COND",
            "continue forward to PC, or until COND holds",
        ),
        (
            "runtil PC|LABEL | if COND",
            "continue backward to PC, or until COND holds",
        ),
        (
            "goto STEP|init|prev|now|@NAME",
            "travel to step STEP from the start",
        ),
        ("mark NAME", "save the step and machine state as mark NAME"),
        (
            "clear KIND",
            "remove every breakpoint, watch, display or mark",
        ),
        (
            "p, print TARGET|COND",
            "show rN, mem[ADDR], park[rN], pc or br",
        ),
        ("p/x|u|d|b TARGET", "show rN, mem[ADDR], pc or br as hex"),
        ("display TARGET|COND", "show a value, or whether COND holds"),
        ("display/x|u|d|b TARGET", "show rN, mem[ADDR], pc or br"),
        ("undisplay ID", "remove a display by its ID"),
        ("disable d|display ID", "disable a display, keeping its ID"),
        ("enable d|display ID", "enable a disabled display"),
        ("displays", "list displays"),
        ("where", "show the step, direction, PC and instruction"),
        ("status", "show the position, step limit, previous stop"),
        ("labels", "list labels by PC with the instruction at each"),
        ("diff [FROM [TO]]", "show what changed from FROM"),
        ("regs[/x|u|d|b]", "show registers as signed"),
        (
            "mem[/x|u|d|b] [START [LEN]]",
            "show data words in that format",
        ),
        (
            "flags [rN]",
            "show park flags, or only the park flag of register rN",
        ),
        (
            "burns",
            "list every BURN in the program by PC with its labels",
        ),
        (
            "parks",
            "list every PARK, WAKE, PARKZ and WAKEZ in the program",
        ),
        ("io[/x|u|d|b]", "show the remaining input and the output"),
        ("disasm [[@]PC|LABEL] [WINDOW]", "show words within WINDOW"),
        ("ios", "list every IN_EXCH and OUT_COMMIT in the program"),
        ("branches", "list every BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA"),
        (
            "halts",
            "list every HALT in the program by PC with its labels",
        ),
        ("mems", "list every EXCH and MXOR in the program by PC"),
        ("swaps", "list every SWAP and CSWAP in the program by PC"),
        (
            "shifts",
            "list every SLLX, SRLX, ROTL and ROTR in the program",
        ),
        ("alus", "list every ALU word (ADD, SUB, XOR, NEG"),
        ("horizons", "list every BURN, IN_EXCH and OUT_COMMIT"),
        (
            "ins",
            "list every IN_EXCH in the program by PC with its labels",
        ),
        (
            "outs",
            "list every OUT_COMMIT in the program by PC with its labels",
        ),
        (
            "find MNEMONIC|rN",
            "list every program word with that mnemonic",
        ),
        ("stats", "show executed step counts by direction and family"),
        ("steps [N|reset]", "show the step limit per command"),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert!(row[column..].starts_with(text), "{row}");
    }
    let names: Vec<_> = rows.iter().map(|row| row[..column].trim_end()).collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    let nav_order = [
        "rpark",
        "branch",
        "rbranch",
        "memory",
        "rmemory",
        "swap",
        "rswap",
        "shift",
        "rshift",
        "alu",
        "ralu",
        "horizon",
        "rhorizon",
        "in",
        "rin",
        "out",
        "rout",
        "until PC|LABEL | if COND",
    ];
    for pair in nav_order.windows(2) {
        assert_eq!(at(pair[1]), at(pair[0]) + 1, "{pair:?}");
    }
    let site_order = [
        "halts",
        "mems",
        "swaps",
        "shifts",
        "alus",
        "horizons",
        "ins",
        "outs",
        "find MNEMONIC|rN",
    ];
    for pair in site_order.windows(2) {
        assert_eq!(at(pair[1]), at(pair[0]) + 1, "{pair:?}");
    }
    assert!(paragraphs[1].contains("disable breaks|watches|displays|all"));
    assert!(paragraphs[1].contains("flags rN fails for a register outside"));
    assert!(paragraphs[1].ends_with("reached or not, and only inspects."));
    assert_eq!(ok(&mut inline("HALT\n", 100), "help"), HELP);

    let cli_help = ok_text(&emu_pipe(&["--help"], ""));
    assert!(cli_help.contains("--commands STR"), "{cli_help}");
    assert!(
        cli_help.contains("[--script FILE | --commands STR]"),
        "{cli_help}"
    );
}

#[test]
fn cli_commands_split_on_semicolons_and_newlines_and_honor_overrides() {
    let output = ok_text(&emu_program(
        "ex_loop.s",
        &[
            "--reg",
            "r1=3",
            "--mem",
            "0=-4",
            "--input",
            "7,8",
            "--commands",
            "s # one\nstate; # none\n\nq; s",
        ],
    ));
    assert_eq!(
        output,
        "F pc=0 ADDI r1, 5 | pc=1 | r1: 3 -> 8\n\
         stepped 1 at pc=1 (top)\n\
         pc=1 br=0 dir=fwd\nregs: r1=8\npark:\nmem: [0]=-4\ninput: 7 8\noutput:\n"
    );

    let output = ok_text(&emu_program(
        "ex_loop.s",
        &["--steps", "2", "--commands", "c;stats"],
    ));
    assert_lines(
        &output,
        &[
            "step limit reached after 2 steps at pc=2",
            "forward steps: 2",
            "backward steps: 0",
            "executed steps: 2",
            "ops: alu=1 shift=0 branch=1 memory=0 swap=0 park=0 io=0 burn=0 control=0",
        ],
    );
}

#[test]
fn cli_commands_report_errors_with_index_and_reject_bad_options() {
    let bad_mem = format!("--commands:2: {}", invalid("memory"));
    for (commands, message) in [
        (
            "s; bogus",
            "--commands:2: invalid command or arguments for 'bogus'",
        ),
        ("# c\ns;\n until nowhere", "--commands:2: unknown label"),
        ("runtil 99", "--commands:1: PC 99 is outside program memory"),
        (
            "s; b back if r1 = 1",
            "--commands:2: single '=' is not an operator",
        ),
        ("s; p/z r1", "--commands:2: invalid print format '/z'"),
        ("s; regs/o", "--commands:2: invalid regs format '/o'"),
        ("s; goto @nope", "--commands:2: no mark named 'nope'"),
        ("steps 0", "--commands:1: step limit must be at least 1"),
        (
            "s; io/z",
            "--commands:2: invalid io format '/z': expected /x, /u, /d or /b",
        ),
        ("s; memory 1", bad_mem.as_str()),
    ] {
        let (_, stderr) = fail_output(&emu_program("ex_loop.s", &["--commands", commands]));
        assert!(stderr.contains(message), "{commands}: {stderr}");
    }
    let (stdout, stderr) = fail_output(&emu_stdin(
        &["--debug", "--commands", "flags r4; flags r32"],
        FAMILY_ALL,
    ));
    assert_eq!(stdout, "park[r4]=Live\n");
    assert!(
        stderr.ends_with("--commands:2: invalid flags target 'r32': expected rN\n"),
        "{stderr}"
    );
    for (args, message) in [
        (&["--commands", ""][..], "--commands needs a command string"),
        (
            &["--commands", "s", "--commands", "s"],
            "--commands can only be given once",
        ),
        (
            &["--commands", "s", "--script", "x"],
            "--script and --commands cannot be combined",
        ),
        (
            &["--commands", "s", "--trace"],
            "--debug conflicts with --trace",
        ),
        (
            &["--commands", "s", "--json"],
            "--debug conflicts with --json",
        ),
    ] {
        let (_, stderr) = fail_output(&emu_program("ex_loop.s", args));
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
    let missing = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--commands")
        .output()
        .unwrap();
    let (_, stderr) = fail_output(&missing);
    assert!(
        stderr.contains("--commands needs a command string"),
        "{stderr}"
    );
}

#[test]
fn cli_commands_run_navigation_conditions_displays_and_bulk_ops() {
    let out = ok_text(&emu_program(
        "ex_loop.s",
        &[
            "--commands",
            "b top; b back if r1==2; w r2; display/b r2; disable all; until back; \
             enable all; goto 5; where; p/x br; diff; clear all; status",
        ],
    ));
    assert_lines(
        &out,
        &[
            "breakpoint at pc=1 (top)",
            "breakpoint at pc=4 (back) if r1 == 2",
            "watchpoint 0: r2",
            "disabled 2 breakpoints, 1 watchpoint, 1 display",
            "until reached pc=4 (back) after 4 steps",
            "enabled 2 breakpoints, 1 watchpoint, 1 display",
            "at step 5 | pc=1 (top)",
            "  1: r2 = 0b00000000000000000000000000000101",
            "step 5 | F pc=1 (top) | CBNZ r2, -3",
            "br = 0xfffffffd",
            "cleared 2 breakpoints, 1 watchpoint, 1 display, 0 marks",
            "breakpoints: 0",
        ],
    );

    let burn = ok_text(&emu_program(
        "op_burn.s",
        &["--commands", "burn; s; rburn; stats; reset; stats"],
    ));
    assert_lines(
        &burn,
        &[
            "burn at pc=1 after 2 steps | machine pc=2",
            "burn at pc=1 after 1 steps | machine pc=2",
            "forward steps: 3",
            "backward steps: 1",
            "reset to pc=0",
            "forward steps: 0",
        ],
    );

    let park = ok_text(&emu_program(
        "op_wake.s",
        &["--commands", "park\nflags\nrpark\nflags"],
    ));
    assert_lines(
        &park,
        &[
            "park at pc=0 after 1 steps | machine pc=1",
            "park[r1]=Live",
            "park at pc=0 after 1 steps | machine pc=0",
            "park[r1]=Peak",
        ],
    );
}

#[test]
fn cli_commands_run_family_navigation_and_site_lists_on_stdin_program() {
    let commands = "branches; mems; swaps; shifts; alus; horizons; ins; outs; \
                    alu; branch; branch; memory; swap; shift; in; out; horizon; \
                    rhorizon; rout; c; status";
    let out = ok_text(&emu_stdin(&["--debug", "--commands", commands], FAMILY_ALL));
    assert_lines(
        &out,
        &[
            "pc=1 (br) | BNZ r1, 2",
            "pc=4 (ex) | EXCH r2, [r0]",
            "pc=5 (sw) | SWAP r1, r2",
            "pc=6 (sl) | SLLX r3, r1, 1",
            "pc=0 | ADDI r6, 1",
            "pc=7 (take) | IN_EXCH r4",
            "pc=8 (emit) | OUT_COMMIT r4",
            "pc=9 (erase) | BURN r6",
            "alu at pc=0 after 1 steps | machine pc=1 (br)",
            "branch at pc=1 (br) after 1 steps | machine pc=3 (join)",
            "branch at pc=3 (join) after 1 steps | machine pc=4 (ex)",
            "memory at pc=4 (ex) after 1 steps | machine pc=5 (sw)",
            "swap at pc=5 (sw) after 1 steps | machine pc=6 (sl)",
            "shift at pc=6 (sl) after 1 steps | machine pc=7 (take)",
            "in at pc=7 (take) after 1 steps | machine pc=8 (emit)",
            "out at pc=8 (emit) after 1 steps | machine pc=9 (erase)",
            "horizon at pc=9 (erase) after 1 steps | machine pc=10 (last)",
            "horizon at pc=9 (erase) after 0 steps | machine pc=10 (last)",
            "stopped: THorizon at pc=9 (erase) after 0 steps | machine pc=10 (last)",
            "stopped: THalt at pc=10 (last) after 0 steps | machine pc=10 (last)",
            "executed: 9 (9 forward, 0 backward)",
        ],
    );
}
