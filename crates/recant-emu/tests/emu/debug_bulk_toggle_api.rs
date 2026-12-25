use recant_emu::debug::{RunReport, Session, Stop, Watch};
use recant_emu::machine::Trap;

use crate::debug_harness::{inline, ok, trapped};

const PROG: &str = "\
        ADDI r1, 1
one:    ADDI r1, 1
two:    ADDI r2, 5
skip:   BNZ r0, skip
three:  ADDI r1, 1
last:   HALT
";

fn halted(steps: u64) -> RunReport {
    trapped(steps, 5, Trap::THalt)
}

#[test]
fn set_all_breaks_enabled_keeps_every_breakpoint_and_condition() {
    let mut s = inline(PROG, 100);
    assert_eq!(s.set_all_breaks_enabled(false), 0);
    assert_eq!(s.set_all_breaks_enabled(true), 0);
    assert!(s.breaks().is_empty());
    s.add_break(4).unwrap();
    assert_eq!(s.set_all_breaks_enabled(false), 1);
    assert!(!s.break_enabled(4));
    assert_eq!(s.set_all_breaks_enabled(true), 1);
    assert!(s.break_enabled(4));
    ok(&mut s, "b one if r1 == 1; b two");
    let cond = |s: &Session| s.break_cond(1).map(ToString::to_string);
    for _ in 0..2 {
        assert_eq!(s.set_all_breaks_enabled(false), 3);
        assert_eq!(s.breaks().iter().copied().collect::<Vec<_>>(), [1, 2, 4]);
        assert!([1, 2, 4].iter().all(|&pc| !s.break_enabled(pc)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 1"));
    }
    assert_eq!(s.cont(), halted(5));
    s.reset();
    assert!([1, 2, 4].iter().all(|&pc| !s.break_enabled(pc)));
    assert_eq!(s.breaks().len(), 3);
    assert!(s.set_break_enabled(2, true));
    assert!(s.break_enabled(2) && !s.break_enabled(1));
    for _ in 0..2 {
        assert_eq!(s.set_all_breaks_enabled(true), 3);
        assert!([1, 2, 4].iter().all(|&pc| s.break_enabled(pc)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 1"));
        assert!(s.break_cond(2).is_none() && s.break_cond(4).is_none());
    }
    assert_eq!(s.cont().stop, Stop::Breakpoint(1));
    s.reset();
    assert!([1, 2, 4].iter().all(|&pc| s.break_enabled(pc)));
    assert!(!s.break_enabled(3));
}

#[test]
fn set_all_watches_enabled_keeps_every_index_and_condition() {
    let mut s = inline(PROG, 100);
    assert_eq!(s.set_all_watches_enabled(false), 0);
    assert_eq!(s.set_all_watches_enabled(true), 0);
    assert_eq!(s.add_watch(Watch::Reg(2)).unwrap(), 0);
    assert_eq!(s.set_all_watches_enabled(false), 1);
    assert!(!s.watch_enabled(0));
    assert_eq!(s.set_all_watches_enabled(true), 1);
    assert!(s.watch_enabled(0));
    ok(&mut s, "w r1 if r1 == 3; w mem[0]");
    let order = [Watch::Reg(2), Watch::Reg(1), Watch::Mem(0)];
    let cond = |s: &Session| s.watch_cond(1).map(ToString::to_string);
    for _ in 0..2 {
        assert_eq!(s.set_all_watches_enabled(false), 3);
        assert_eq!(s.watches(), order);
        assert!((0..3).all(|index| !s.watch_enabled(index)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 3"));
    }
    assert_eq!(s.cont(), halted(5));
    s.reset();
    assert!((0..3).all(|index| !s.watch_enabled(index)));
    assert!(s.set_watch_enabled(2, true));
    assert!(s.watch_enabled(2) && !s.watch_enabled(0));
    for _ in 0..2 {
        assert_eq!(s.set_all_watches_enabled(true), 3);
        assert_eq!(s.watches(), order);
        assert!((0..3).all(|index| s.watch_enabled(index)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 3"));
        assert!(s.watch_cond(0).is_none() && s.watch_cond(2).is_none());
    }
    assert!(matches!(s.cont().stop, Stop::Watchpoint(_)));
    assert_eq!(s.position(), 3);
    s.reset();
    assert!((0..3).all(|index| s.watch_enabled(index)));
    assert!(!s.watch_enabled(3));
}

#[test]
fn set_all_displays_enabled_keeps_every_display_id() {
    let mut s = inline(PROG, 100);
    assert_eq!(s.set_all_displays_enabled(false), 0);
    assert_eq!(s.set_all_displays_enabled(true), 0);
    assert_eq!(ok(&mut s, "displays"), "no displays\n");
    ok(&mut s, "display r1");
    assert_eq!(s.set_all_displays_enabled(false), 1);
    assert_eq!(ok(&mut s, "displays"), "display 1: r1 [disabled]\n");
    assert_eq!(s.set_all_displays_enabled(true), 1);
    assert_eq!(ok(&mut s, "displays"), "display 1: r1\n");
    ok(
        &mut s,
        "display/x r2; display r1 == 3; undisplay 2; display mem[0]",
    );
    let off = "display 1: r1 [disabled]\n\
               display 3: r1 == 3 [disabled]\n\
               display 4: mem[0] [disabled]\n";
    let on = "display 1: r1\ndisplay 3: r1 == 3\ndisplay 4: mem[0]\n";
    for _ in 0..2 {
        assert_eq!(s.set_all_displays_enabled(false), 3);
        assert_eq!(ok(&mut s, "displays"), off);
    }
    let stepped = ok(&mut s, "s");
    assert_eq!(stepped, ok(&mut inline(PROG, 100), "s"));
    assert!(!stepped.contains("displays:"), "{stepped}");
    s.reset();
    assert_eq!(ok(&mut s, "displays"), off);
    assert_eq!(
        ok(&mut s, "enable d 3; displays"),
        "enabled display 3: r1 == 3\n\
         display 1: r1 [disabled]\n\
         display 3: r1 == 3\n\
         display 4: mem[0] [disabled]\n"
    );
    for _ in 0..2 {
        assert_eq!(s.set_all_displays_enabled(true), 3);
        assert_eq!(ok(&mut s, "displays"), on);
    }
    s.reset();
    assert_eq!(ok(&mut s, "displays"), on);
    assert!(ok(&mut s, "display r2").starts_with("display 5: r2\n"));
}
