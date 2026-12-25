use recant_emu::debug::{RunReport, Session, Stop, Totals, Watch};
use recant_emu::family::{FAMILIES, Family};
use recant_emu::machine::{LIVE, NULL_ZERO, PEAK};

use crate::debug_harness::{fixture, halt, inline, report, step, step_back};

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

fn ops(totals: &Totals) -> Vec<u64> {
    FAMILIES.iter().map(|&f| totals.count(f)).collect()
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
