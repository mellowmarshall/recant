use recant_emu::debug::{Change, RunReport, Session, Stop, Watch};
use recant_emu::debug_cond::Cond;
use recant_emu::machine::{Machine, PEAK};

use crate::debug_harness::{batch, fixture, halt, interactive, report};

fn cond(session: &Session, text: &str) -> Cond {
    Cond::parse(text, session.machine()).unwrap()
}

fn machine() -> Machine {
    let mut m = Machine::new(vec![0; 8], 8, 4);
    m.regs[1] = -5i32 as u32;
    m.regs[2] = 7;
    m.mem[3] = 0xffff_ffff;
    m.park[2] = PEAK;
    m.pc = 3;
    m.br = 2;
    m
}

#[test]
fn conditions_read_registers_memory_flags_pc_and_br() {
    let m = machine();
    for (text, expected) in [
        ("r1 < 0", true),
        ("-5 == r1", true),
        ("-6 < r1", true),
        ("r1 >= -5", true),
        ("r1 > -5", false),
        ("5 <= r2", true),
        ("r2 != 7", false),
        ("r0 == 0", true),
        ("mem[3] == 0xffffffff", true),
        ("mem[3] == -1", true),
        ("mem[3] < 0", true),
        ("mem[0] == 0X0", true),
        ("r1 == -0x5", true),
        ("park[r2] == Peak", true),
        ("Peak == park[r2]", true),
        ("park[r1] == Live", true),
        ("park[r1] != NullZero", true),
        ("park[r1] == park[r2]", false),
        ("pc == 3 && br == 2", true),
        ("pc > br", true),
        ("!r1 == 0", true),
        ("!!(r2 == 7)", true),
        ("r2 == 1 || r2 == 7 && pc == 3", true),
        ("(r2 == 1 || r2 == 7) && pc == 4", false),
        ("!(r2 == 7 || pc == 0)", false),
    ] {
        let c = Cond::parse(text, &m).unwrap();
        assert_eq!(c.holds(&m), expected, "{text}");
        assert_eq!(Cond::parse(&c.to_string(), &m).unwrap(), c, "{text}");
    }
}

#[test]
fn conditions_print_canonically_with_minimal_parentheses() {
    let m = machine();
    for (text, canonical) in [
        ("!r1==0", "!(r1 == 0)"),
        ("!!(r1==0)", "!!(r1 == 0)"),
        (
            "(r1==1||r1==2)&&mem[0]<10",
            "(r1 == 1 || r1 == 2) && mem[0] < 10",
        ),
        ("((r1 == 1)) && (r2 == 2)", "r1 == 1 && r2 == 2"),
        (
            "r1 == 1 || (r2 == 2 && pc == 3)",
            "r1 == 1 || r2 == 2 && pc == 3",
        ),
        (
            "r1 == 1 || (r2 == 2 || pc == 3)",
            "r1 == 1 || (r2 == 2 || pc == 3)",
        ),
        ("0xffffffff == r1", "-1 == r1"),
        ("mem[ 1 + 2 ] != 0", "mem[3] != 0"),
        ("park[R2]==Peak", "park[r2] == Peak"),
    ] {
        assert_eq!(Cond::parse(text, &m).unwrap().to_string(), canonical);
    }
}

#[test]
fn conditions_reject_bad_syntax_and_types_cleanly() {
    let m = machine();
    for (text, message) in [
        ("", "empty condition"),
        ("   ", "empty condition"),
        ("mem[4] == 0", "mem[4] is outside data memory"),
        ("mem[-1] == 0", "mem[-1] is outside data memory"),
        ("mem[1 == 0", "missing ']'"),
        ("r8 == 0", "register r8 is outside the machine's state"),
        ("r32 == 0", "invalid register 'r32'"),
        ("park[r9] == Live", "outside the machine's state"),
        ("1 == 1", "cannot compare two literals"),
        ("Live == Peak", "cannot compare two literals"),
        ("park[r1] < Peak", "park flags only support == and !="),
        ("r1 == Live", "cannot compare a park flag with a word"),
        ("park[r1] == 0", "cannot compare a park flag with a word"),
        ("r1 = 1", "use '==' for equality"),
        ("r1 == 1 & r2 == 2", "use '&&'"),
        ("r1 == 1 | r2 == 2", "use '||'"),
        ("r1 == 4294967296", "invalid integer '4294967296'"),
        ("r1 == -2147483649", "invalid integer '-2147483649'"),
        ("r1 == 0x", "invalid integer '0x'"),
        ("(r1 == 1", "missing ')'"),
        ("r1 == 1)", "unmatched ')'"),
        ("r1 == 1 r2", "unexpected 'r2' after condition"),
        ("r1", "expected a comparison after 'r1'"),
        ("!r1", "expected a comparison after 'r1'"),
        ("r1 ==", "expected an operand at end of condition"),
        ("r1 == é", "unexpected character 'é'"),
        ("ré == 1", "unexpected character 'é'"),
        ("live == park[r1]", "invalid operand 'live'"),
        ("r1 == 1 &&", "expected an operand at end"),
    ] {
        let error = Cond::parse(text, &m).unwrap_err();
        assert!(error.contains(message), "{text}: {error}");
    }
}

#[test]
fn conditional_breakpoints_stop_only_when_the_condition_holds() {
    let mut s = fixture("ex_loop.s", 100);
    let back = s.labels()["back"];
    assert_eq!(s.add_break_if(back, Some(cond(&s, "r1 == 2"))), Ok(true));
    assert_eq!(s.break_cond(back).unwrap().to_string(), "r1 == 2");
    assert_eq!(s.cont(), report(12, Stop::Breakpoint(back)));
    assert_eq!((s.machine().regs[1], s.machine().regs[2]), (2, 12));
    assert_eq!(s.cont(), report(9, halt(5)));

    assert_eq!(s.rcont(), report(9, Stop::Breakpoint(back)));
    assert_eq!(s.machine().regs[1], 2);
    assert_eq!(s.rcont(), report(12, Stop::Start));

    assert_eq!(s.add_break_if(back, Some(cond(&s, "r1 == 0"))), Ok(false));
    assert_eq!(s.cont(), report(20, Stop::Breakpoint(back)));
    s.reset();
    assert_eq!(s.break_cond(back).unwrap().to_string(), "r1 == 0");
    assert_eq!(s.add_break(back), Ok(false));
    assert!(s.break_cond(back).is_none());
    assert_eq!(s.cont(), report(4, Stop::Breakpoint(back)));

    s.add_break_if(back, Some(cond(&s, "r1 == 3"))).unwrap();
    assert!(s.delete_break(back));
    assert!(s.break_cond(back).is_none());
    assert!(s.add_break_if(99, None).is_err());
}

#[test]
fn conditional_watchpoints_need_a_change_and_the_condition() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(s.add_watch(Watch::Reg(1)), Ok(0));
    assert_eq!(
        s.add_watch_if(Watch::Reg(2), Some(cond(&s, "r2 > 12"))),
        Ok(1)
    );
    s.unwatch(0).unwrap();
    assert_eq!(s.watch_cond(0).unwrap().to_string(), "r2 > 12");
    assert!(s.watch_cond(1).is_none());
    let hit = |before, after| {
        let target = Watch::Reg(2);
        Stop::Watchpoint(vec![(
            0,
            Change {
                target,
                before,
                after,
            },
        )])
    };
    assert_eq!(s.cont(), report(15, hit(12, 14)));
    assert_eq!(s.cont(), report(4, hit(14, 15)));
    assert_eq!(s.cont(), report(2, halt(5)));
    assert_eq!(s.rcont(), report(3, hit(15, 14)));
    assert_eq!(s.rcont(), report(18, Stop::Start));

    assert_eq!(
        s.add_watch_if(Watch::Reg(2), Some(cond(&s, "r1 == 3 && r2 > 0"))),
        Ok(0)
    );
    assert_eq!(s.cont(), report(11, hit(9, 12)));
    s.reset();
    assert_eq!(s.watch_cond(0).unwrap().to_string(), "r1 == 3 && r2 > 0");
    assert_eq!(s.add_watch(Watch::Reg(2)), Ok(0));
    assert!(s.watch_cond(0).is_none());
    assert_eq!(s.cont(), report(3, hit(0, 5)));

    let mut m = fixture("ex_loop.s", 100);
    m.add_watch_if(Watch::Mem(0), Some(cond(&m, "pc == 0")))
        .unwrap();
    assert_eq!(m.cont(), report(21, halt(5)));

    let mut p = fixture("op_park.s", 100);
    p.add_watch_if(Watch::Park(1), Some(cond(&p, "park[r1] == Peak")))
        .unwrap();
    let RunReport { steps, stop } = p.cont();
    assert_eq!(steps, 2);
    assert!(matches!(stop, Stop::Watchpoint(_)), "{stop:?}");
    assert_eq!(p.machine().park[1], PEAK);
    p.add_watch_if(Watch::Park(1), Some(cond(&p, "park[r1] == NullZero")))
        .unwrap();
    assert_eq!(p.rcont(), report(2, Stop::Start));
}

#[test]
fn conditional_until_and_runtil_step_until_the_condition_holds() {
    let mut s = fixture("ex_loop.s", 100);
    let c = cond(&s, "r2 >= 9 && !(r1 == 3)");
    let text = c.to_string();
    assert_eq!(s.run_until_cond(&c), report(7, Stop::UntilCond(text)));
    let five = cond(&s, "r1 == 5");
    assert_eq!(
        s.run_runtil_cond(&five),
        report(4, Stop::UntilCond("r1 == 5".into()))
    );
    assert_eq!(s.machine().pc, 3);
    assert_eq!(
        s.run_runtil_cond(&cond(&s, "r1 == 7")),
        report(3, Stop::Start)
    );
    assert_eq!(s.run_until_cond(&cond(&s, "r1 == 9")), report(21, halt(5)));

    s.reset();
    s.add_break(3).unwrap();
    assert_eq!(
        s.run_until_cond(&cond(&s, "r2 == 5")),
        report(3, Stop::Breakpoint(3))
    );
    assert!(s.delete_break(3));
    s.reset();
    s.add_watch(Watch::Reg(2)).unwrap();
    let RunReport { steps, stop } = s.run_until_cond(&cond(&s, "r2 == 5"));
    assert_eq!(steps, 3);
    assert!(matches!(stop, Stop::Watchpoint(_)), "{stop:?}");

    let mut limited = fixture("ex_loop.s", 3);
    let never = cond(&limited, "r2 == 15");
    assert_eq!(limited.run_until_cond(&never), report(3, Stop::Limit));
}

#[test]
fn an_empty_terminal_line_repeats_the_last_execution_command() {
    let mut s = fixture("ex_loop.s", 100);
    let out = interactive(&mut s, "s\n\n\nregs\n\nuntil if bogus\n\n");
    assert_eq!(s.totals().forward, 5);
    assert_eq!(s.machine().pc, 1);
    assert!(out.contains("error: invalid operand 'bogus'"), "{out}");
    assert_eq!(out.matches("stepped 1 at").count(), 5, "{out}");

    let mut s = fixture("ex_loop.s", 100);
    let out = interactive(&mut s, "until if r2 > 0 && pc == 4\n\nstate\n\n");
    assert_eq!(s.machine().regs[2], 12);
    assert_eq!(out.matches("until r2 > 0 && pc == 4 reached").count(), 3);

    let mut s = fixture("ex_loop.s", 100);
    let out = interactive(&mut s, "until r1 == 3\nsb 2\n\nbreak back\n\nc\nhelp\n");
    assert_eq!(s.totals().backward, 6);
    assert!(out.contains("breakpoint at pc=4 (back)"), "{out}");

    let mut s = fixture("ex_loop.s", 100);
    let out = batch(&mut s, "\n\ns\n\n\n");
    assert_eq!(s.totals().forward, 1);
    assert_eq!(
        out,
        "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n"
    );
}
