#![doc = "Debugger v3 tests: --commands, burn/rburn, park/rpark, until/runtil and stats."]

use std::convert::Infallible;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use recant_emu::asm::assemble;
use recant_emu::debug::{RunReport, Session, Stop, Totals, Watch};
use recant_emu::family::{FAMILIES, Family};
use recant_emu::machine::{LIVE, NULL_ZERO, PEAK, Trap};

const BURNS: &str = "
        ADDI  r1, 77
        BURN  r1
        ADDI  r2, 1
        BURN  r2
        HALT
";

const PARKS: &str = "
        ADDI  r1, 9
        PARK  r1
        WAKE  r1
        PARKZ r4
        WAKEZ r4
        HALT
";

fn programs() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/programs"))
}

fn inline(source: &str, max_steps: u64) -> Session {
    Session::from_program(assemble(source).unwrap(), max_steps)
}

fn fixture(name: &str, max_steps: u64) -> Session {
    let source = fs::read_to_string(programs().join(name)).unwrap();
    inline(&source, max_steps)
}

fn report(steps: u64, stop: Stop) -> RunReport {
    RunReport { steps, stop }
}

fn halt(pc: u32) -> Stop {
    Stop::Trap {
        pc,
        trap: Trap::THalt,
    }
}

fn step(session: &mut Session, count: u64) -> RunReport {
    session.step(count, |_| Ok::<_, Infallible>(())).unwrap()
}

fn step_back(session: &mut Session, count: u64) -> RunReport {
    session
        .step_back(count, |_| Ok::<_, Infallible>(()))
        .unwrap()
}

#[test]
fn burn_stops_after_each_burn_and_rburn_stops_at_the_horizon() {
    let mut s = inline(BURNS, 100);
    let initial = s.machine().clone();
    assert_eq!(s.run_to_burn(), report(2, Stop::Burn(1)));
    assert_eq!((s.machine().pc, s.machine().regs[1]), (2, 0));
    assert_eq!(s.run_to_burn(), report(2, Stop::Burn(3)));
    assert_eq!((s.machine().pc, s.machine().regs[2]), (4, 0));
    assert_eq!(s.run_to_burn(), report(0, halt(4)));

    let after = s.machine().clone();
    assert_eq!(s.run_to_rburn(), report(0, Stop::Burn(3)));
    assert_eq!(s.machine(), &after);

    s.reset();
    assert_eq!(s.run_to_burn(), report(2, Stop::Burn(1)));
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.machine().regs[2], 1);
    assert_eq!(s.run_to_rburn(), report(1, Stop::Burn(1)));
    assert_eq!((s.machine().pc, s.machine().regs[2]), (2, 0));

    s.reset();
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.run_to_rburn(), report(1, Stop::Start));
    assert_eq!(s.machine(), &initial);
}

#[test]
fn burn_and_rburn_stop_early_on_breakpoints_watchpoints_and_the_limit() {
    let mut s = inline(BURNS, 100);
    s.add_break(1).unwrap();
    assert_eq!(s.run_to_burn(), report(1, Stop::Breakpoint(1)));
    assert_eq!(s.run_to_burn(), report(1, Stop::Burn(1)));
    assert!(s.delete_break(1));

    s.reset();
    step(&mut s, 1);
    s.add_watch(Watch::Reg(1)).unwrap();
    let RunReport { steps, stop } = s.run_to_burn();
    assert_eq!(steps, 1);
    assert!(
        matches!(&stop, Stop::Watchpoint(hits) if hits[0].1.after == 0),
        "{stop:?}"
    );
    s.unwatch(0).unwrap();

    step(&mut s, 1);
    s.add_break(2).unwrap();
    assert_eq!(s.run_to_rburn(), report(1, Stop::Breakpoint(2)));

    let mut limited = inline(BURNS, 1);
    assert_eq!(limited.run_to_burn(), report(1, Stop::Limit));
    assert_eq!(limited.run_to_burn(), report(1, Stop::Burn(1)));
}

#[test]
fn park_and_rpark_cross_every_park_instruction_both_ways() {
    let mut s = inline(PARKS, 100);
    let initial = s.machine().clone();
    let flags = |s: &Session| (s.machine().park[1], s.machine().park[4]);
    assert_eq!(s.run_to_park(), report(2, Stop::Park(1)));
    assert_eq!(flags(&s), (PEAK, LIVE));
    assert_eq!(s.run_to_park(), report(1, Stop::Park(2)));
    assert_eq!(flags(&s), (LIVE, LIVE));
    assert_eq!(s.run_to_park(), report(1, Stop::Park(3)));
    assert_eq!(flags(&s), (LIVE, NULL_ZERO));
    assert_eq!(s.run_to_park(), report(1, Stop::Park(4)));
    assert_eq!(flags(&s), (LIVE, LIVE));
    assert_eq!(s.run_to_park(), report(0, halt(5)));

    assert_eq!(s.run_to_rpark(), report(1, Stop::Park(4)));
    assert_eq!(flags(&s), (LIVE, NULL_ZERO));
    assert_eq!(s.run_to_rpark(), report(1, Stop::Park(3)));
    assert_eq!(flags(&s), (LIVE, LIVE));
    assert_eq!(s.run_to_rpark(), report(1, Stop::Park(2)));
    assert_eq!(flags(&s), (PEAK, LIVE));
    assert_eq!(s.run_to_rpark(), report(1, Stop::Park(1)));
    assert_eq!((flags(&s), s.machine().pc), ((LIVE, LIVE), 1));
    assert_eq!(s.run_to_rpark(), report(1, Stop::Start));
    assert_eq!(s.machine(), &initial);

    s.add_watch(Watch::Park(4)).unwrap();
    s.add_break(2).unwrap();
    assert_eq!(s.run_to_park(), report(2, Stop::Breakpoint(2)));
    assert_eq!(s.run_to_park(), report(1, Stop::Park(2)));
    let RunReport { steps, stop } = s.run_to_park();
    assert_eq!(steps, 1);
    assert!(matches!(stop, Stop::Watchpoint(_)), "{stop:?}");
}

#[test]
fn until_and_runtil_use_one_shot_targets_and_honor_other_stops() {
    let mut s = fixture("ex_loop.s", 100);
    let back = s.labels()["back"];
    let top = s.labels()["top"];
    assert_eq!(s.run_until(back), report(4, Stop::Until(back)));
    assert!(s.breaks().is_empty());
    assert_eq!(s.run_runtil(top), report(3, Stop::Until(top)));
    assert!(s.breaks().is_empty());

    s.add_break(2).unwrap();
    assert_eq!(s.run_until(back), report(1, Stop::Breakpoint(2)));
    assert!(s.delete_break(2));
    assert_eq!(s.run_runtil(0), report(2, Stop::Until(0)));

    s.reset();
    assert_eq!(s.run_until(0), report(21, halt(5)));
    s.reset();
    step(&mut s, 2);
    assert_eq!(s.run_runtil(back), report(2, Stop::Start));

    s.reset();
    s.add_watch(Watch::Reg(2)).unwrap();
    let RunReport { steps, stop } = s.run_until(5);
    assert_eq!(steps, 3);
    assert!(matches!(stop, Stop::Watchpoint(_)), "{stop:?}");

    let mut limited = fixture("ex_loop.s", 3);
    assert_eq!(limited.run_until(5), report(3, Stop::Limit));
}

fn ops(totals: &Totals) -> Vec<u64> {
    FAMILIES.iter().map(|&f| totals.count(f)).collect()
}

#[test]
fn stats_count_executed_steps_by_direction_and_family_and_reset() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(s.totals(), &Totals::default());
    step(&mut s, 3);
    step_back(&mut s, 1);
    assert_eq!(s.cont(), report(19, halt(5)));
    let t = s.totals().clone();
    assert_eq!((t.forward, t.backward, t.executed()), (22, 1, 23));
    assert_eq!(ops(&t).iter().sum::<u64>(), 23);
    assert_eq!(t.count(Family::Control), 0);
    assert_eq!(step(&mut s, 5), report(0, halt(5)));
    assert_eq!(s.totals(), &t);
    s.reset();
    assert_eq!(s.totals(), &Totals::default());

    let mut s = inline(BURNS, 100);
    s.run_to_burn();
    step(&mut s, 5);
    s.run_to_rburn();
    let t = s.totals();
    assert_eq!((t.forward, t.backward), (4, 0));
    assert_eq!((t.count(Family::Burn), t.count(Family::Alu)), (2, 2));

    let mut s = inline(PARKS, 100);
    s.run_to_park();
    s.run_until(4);
    s.run_to_rpark();
    let t = s.totals();
    assert_eq!((t.forward, t.backward), (4, 1));
    assert_eq!((t.count(Family::Park), t.count(Family::Alu)), (4, 1));
}

fn emu(program: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg(programs().join(program))
        .output()
        .unwrap()
}

fn ok(output: Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && stderr.is_empty(), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

fn failure(output: Output) -> String {
    assert!(!output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

fn assert_lines(output: &str, expected: &[&str]) {
    for &line in expected {
        assert!(
            output.lines().any(|actual| actual == line),
            "missing {line:?}:\n{output}"
        );
    }
}

#[test]
fn cli_commands_split_on_semicolons_and_newlines_and_honor_overrides() {
    let output = ok(emu(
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

    let output = ok(emu("ex_loop.s", &["--steps", "2", "--commands", "c;stats"]));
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
fn cli_navigates_burns_parks_and_targets() {
    let output = ok(emu(
        "op_burn.s",
        &["--commands", "burn; regs; s; rburn; stats; reset; stats"],
    ));
    assert_lines(
        &output,
        &[
            "burn at pc=1 after 2 steps | machine pc=2",
            "r1=0",
            "burn at pc=1 after 1 steps | machine pc=2",
            "forward steps: 3",
            "backward steps: 1",
            "executed steps: 4",
            "reset to pc=0",
            "forward steps: 0",
        ],
    );

    let output = ok(emu(
        "op_wake.s",
        &["--commands", "park\nflags\nrpark\nflags"],
    ));
    assert_lines(
        &output,
        &[
            "park at pc=0 after 1 steps | machine pc=1",
            "park[r1]=Live",
            "park at pc=0 after 1 steps | machine pc=0",
            "park[r1]=Peak",
        ],
    );

    let output = ok(emu(
        "ex_loop.s",
        &["--commands", "until back; bl; runtil 1; until 0"],
    ));
    assert_lines(
        &output,
        &[
            "until reached pc=4 (back) after 4 steps",
            "no breakpoints",
            "until reached pc=1 (top) after 3 steps",
            "stopped: THalt at pc=5 after 20 steps | machine pc=5",
        ],
    );
}

#[test]
fn cli_commands_report_errors_with_the_command_index_and_reject_bad_options() {
    for (commands, message) in [
        (
            "s; bogus",
            "--commands:2: invalid command or arguments for 'bogus'",
        ),
        ("# c\ns;\n until nowhere", "--commands:2: unknown label"),
        ("runtil 99", "--commands:1: PC 99 is outside program memory"),
        (
            "s; s; until",
            "--commands:3: invalid command or arguments for 'until'",
        ),
    ] {
        let error = failure(emu("ex_loop.s", &["--commands", commands]));
        assert!(error.contains(message), "{commands}: {error}");
    }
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
        let error = failure(emu("ex_loop.s", args));
        assert!(error.contains(message), "{args:?}: {error}");
    }
    let missing = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--commands")
        .output()
        .unwrap();
    assert!(failure(missing).contains("--commands needs a command string"));
}

#[test]
fn cli_help_documents_commands_and_debugger_help_lists_v3_commands() {
    let help = ok(Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--help")
        .output()
        .unwrap());
    assert!(help.contains("--commands STR"));
    assert!(help.contains("[--script FILE | --commands STR]"));
    let help = ok(emu("ex_loop.s", &["--commands", "help"]));
    for command in [
        "burn ",
        "rburn ",
        "park ",
        "rpark ",
        "until PC|LABEL",
        "runtil PC|LABEL",
        "stats ",
    ] {
        assert!(help.lines().any(|l| l.starts_with(command)), "{command}");
    }
    assert_eq!(help, recant_emu::debug::HELP);
}
