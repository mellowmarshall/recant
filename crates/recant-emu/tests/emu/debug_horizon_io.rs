use recant_emu::debug::{RunReport, Stop};
use recant_emu::machine::{Dir, Trap};

use crate::debug_harness::{inline, ok, report, step, trapped};

const HORIZON_MAIN: &str = "\
.input 42
.reg r2, 5
        ADDI r2, 1
take:   IN_EXCH r1
        ADDI r1, 3
emit:   OUT_COMMIT r1
        ADDI r2, 2
erase:  BURN r1
        ADDI r2, 4
done:   HALT
";

const HORIZON_SITES: &str = "\
pc=1 (take) | IN_EXCH r1
pc=3 (emit) | OUT_COMMIT r1
pc=5 (erase) | BURN r1
";

const HORIZON_PLAIN: &str = "\
.reg r1, 3
.reg r2, 4
.data 0, 7
        ADDI r1, 1
        SLLX r3, r1, 1
        SWAP r1, r2
        EXCH r1, [r0]
        PARK r2
        WAKE r2
from_b: BRA to_b
to_b:   CBRA from_b
        HALT
";

const IO_MAIN: &str = "\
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

const IO_PLAIN: &str = "\
.regs 8
    ADDI r1, 3
    ADD r2, r1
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

fn horizon(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Horizon(pc),
    }
}

#[test]
fn run_to_horizon_stops_after_each_in_out_and_burn_then_halts() {
    let mut s = inline(HORIZON_MAIN, 100);
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (2, 2, 42)
    );
    assert!(s.machine().input.is_empty());

    assert_eq!(s.run_to_horizon(), horizon(2, 3));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (4, 4, 45)
    );
    assert_eq!(s.machine().output, vec![45]);

    assert_eq!(s.run_to_horizon(), horizon(2, 5));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (6, 6, 0)
    );

    assert_eq!(s.run_to_horizon(), trapped(1, 7, Trap::THalt));
    assert_eq!(s.run_to_horizon(), trapped(0, 7, Trap::THalt));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[2]),
        (7, 7, 12)
    );
}

#[test]
fn run_to_rhorizon_stops_at_every_horizon_boundary_and_start() {
    let mut s = inline(HORIZON_MAIN, 100);
    assert_eq!(s.cont(), trapped(7, 7, Trap::THalt));
    assert_eq!(s.run_to_rhorizon(), horizon(1, 5));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[2]),
        (6, 6, 8)
    );
    let at_burn = s.machine().clone();
    assert_eq!(s.run_to_rhorizon(), horizon(0, 5));
    assert_eq!(s.machine(), &at_burn);

    s.reset();
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(s.run_to_horizon(), horizon(2, 3));
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.machine().regs[2], 8);
    assert_eq!(s.run_to_rhorizon(), horizon(1, 3));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[2]),
        (4, 4, 6)
    );
    let at_out = s.machine().clone();
    assert_eq!(s.run_to_rhorizon(), horizon(0, 3));
    assert_eq!(s.machine(), &at_out);

    s.reset();
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.machine().regs[1], 45);
    assert_eq!(s.run_to_rhorizon(), horizon(1, 1));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (2, 2, 42)
    );
    let at_in = s.machine().clone();
    assert_eq!(s.run_to_rhorizon(), horizon(0, 1));
    assert_eq!(s.machine(), &at_in);

    s.reset();
    let initial = s.machine().clone();
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.run_to_rhorizon(), report(1, Stop::Start));
    assert_eq!(s.machine(), &initial);

    let mut brk = inline(HORIZON_MAIN, 100);
    assert_eq!(brk.run_to_horizon(), horizon(2, 1));
    assert_eq!(brk.run_to_horizon(), horizon(2, 3));
    assert_eq!(step(&mut brk, 1), report(1, Stop::Completed));
    brk.add_break(4).unwrap();
    assert_eq!(brk.run_to_rhorizon(), report(1, Stop::Breakpoint(4)));
    assert_eq!(brk.run_to_rhorizon(), horizon(0, 3));
    assert_eq!(step(&mut brk, 1), report(1, Stop::Completed));
    assert!(brk.set_break_enabled(4, false));
    assert_eq!(brk.run_to_rhorizon(), horizon(1, 3));
}

#[test]
fn rburn_still_traps_thorizon_on_in_and_out_while_rhorizon_stops_cleanly() {
    let mut s = inline(HORIZON_MAIN, 100);
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.run_to_rburn(), trapped(1, 1, Trap::THorizon));
    assert_eq!(s.run_to_rhorizon(), horizon(0, 1));

    assert_eq!(s.run_to_horizon(), horizon(2, 3));
    assert_eq!(step(&mut s, 1), report(1, Stop::Completed));
    assert_eq!(s.run_to_rburn(), trapped(1, 3, Trap::THorizon));
    assert_eq!(s.run_to_rhorizon(), horizon(0, 3));
}

#[test]
fn horizon_and_rhorizon_skip_non_horizon_families_and_preserve_non_horizon_traps() {
    let mut plain = inline(HORIZON_PLAIN, 100);
    assert_eq!(plain.run_to_horizon(), trapped(8, 8, Trap::THalt));
    assert_eq!(plain.run_to_rhorizon(), report(8, Stop::Start));

    let mut empty_in = inline("IN_EXCH r1\nHALT\n", 100);
    assert_eq!(empty_in.run_to_horizon(), trapped(0, 0, Trap::TIn));

    let mut nonzero_in = inline(".input 9\n.reg r1, 1\nIN_EXCH r1\nHALT\n", 100);
    assert_eq!(nonzero_in.run_to_horizon(), trapped(0, 0, Trap::TNull));

    let mut zero_dst = inline(".input 9\nIN_EXCH r0\nHALT\n", 100);
    assert_eq!(zero_dst.run_to_horizon(), trapped(0, 0, Trap::TZero));

    let mut parked_fwd = inline(".input 9\nPARK r1\nIN_EXCH r1\nHALT\n", 100);
    assert_eq!(parked_fwd.run_to_horizon(), trapped(1, 1, Trap::TPark));

    let mut parked_bwd = inline(".park r1, 1\n.pc after\nIN_EXCH r1\nafter: HALT\n", 100);
    assert_eq!(parked_bwd.run_to_rhorizon(), trapped(0, 0, Trap::TPark));
}

#[test]
fn horizons_lists_every_horizon_word_by_pc_including_unreached() {
    let mut s = inline(HORIZON_MAIN, 100);
    assert_eq!(ok(&mut s, "horizons"), HORIZON_SITES);
    assert_eq!((s.position(), s.machine().pc), (0, 0));
    assert!(ok(&mut s, "status").contains("previous: none\n"));

    let mut plain = inline(HORIZON_PLAIN, 100);
    assert_eq!(ok(&mut plain, "horizons"), "no horizons\n");
    let mut empty = inline("", 100);
    assert_eq!(ok(&mut empty, "horizons"), "no horizons\n");

    let unreached_src = "\
        ADDI r1, 1
        HALT
dead_in: IN_EXCH r2
dead_out: OUT_COMMIT r2
dead_burn: BURN r2
";
    let mut unreached = inline(unreached_src, 100);
    assert_eq!(
        ok(&mut unreached, "horizons"),
        "pc=2 (dead_in) | IN_EXCH r2\n\
         pc=3 (dead_out) | OUT_COMMIT r2\n\
         pc=4 (dead_burn) | BURN r2\n"
    );
    assert_eq!(unreached.run_to_horizon(), trapped(1, 1, Trap::THalt));
}

#[test]
fn in_and_out_navigate_forward_and_skip_other_horizons() {
    let mut session = inline(IO_MAIN, 100);

    let r1 = session.run_to_in();
    assert_eq!(r1, report(2, Stop::In(1)));
    assert_eq!((session.machine().pc, session.machine().regs[2]), (2, 11));

    let r2 = session.run_to_in();
    assert_eq!(r2, report(5, Stop::In(6)));
    assert_eq!((session.machine().pc, session.machine().regs[4]), (7, 22));

    assert_eq!(session.run_to_in(), trapped(1, 8, Trap::THalt));

    let mut out_s = inline(IO_MAIN, 100);
    let o1 = out_s.run_to_out();
    assert_eq!(o1, report(4, Stop::Out(3)));
    assert_eq!(out_s.machine().pc, 4);
    assert_eq!(out_s.machine().output, vec![12]);

    let o2 = out_s.run_to_out();
    assert_eq!(o2, report(4, Stop::Out(7)));
    assert_eq!(out_s.machine().pc, 8);
    assert_eq!(out_s.machine().output, vec![12, 22]);

    assert_eq!(out_s.run_to_out(), trapped(0, 8, Trap::THalt));
}

#[test]
fn rin_and_rout_stop_on_matching_horizon_and_trap_on_others() {
    let mut session = inline(IO_MAIN, 100);
    assert_eq!(
        ok(&mut session, "c"),
        "stopped: THalt at pc=8 (done) after 8 steps | machine pc=8 (done)\n"
    );

    assert_eq!(session.run_to_rin(), trapped(0, 7, Trap::THorizon));
    assert_eq!(session.machine().pc, 8);

    assert_eq!(session.run_to_rout(), report(0, Stop::Out(7)));
    assert_eq!(session.machine().pc, 8);

    assert_eq!(
        ok(&mut session, "goto 7"),
        "at step 7 | pc=7 (second_out)\n"
    );
    assert_eq!(session.run_to_rin(), report(0, Stop::In(6)));
    assert_eq!(session.machine().pc, 7);
    assert_eq!(session.run_to_rout(), trapped(0, 6, Trap::THorizon));

    assert_eq!(ok(&mut session, "goto 6"), "at step 6 | pc=6 (second_in)\n");
    assert_eq!(session.run_to_rin(), trapped(0, 5, Trap::THorizon));
    assert_eq!(session.run_to_rout(), trapped(0, 5, Trap::THorizon));

    assert_eq!(ok(&mut session, "goto 1"), "at step 1 | pc=1 (first_in)\n");
    assert_eq!(session.run_to_rin(), report(1, Stop::Start));
    assert_eq!(session.position(), 0);

    let mut plain = inline(IO_PLAIN, 100);
    assert_eq!(plain.run_to_in(), trapped(2, 2, Trap::THalt));
    assert_eq!(plain.run_to_rout(), report(2, Stop::Start));
    assert_eq!(plain.position(), 0);
}

#[test]
fn in_out_preserve_machine_dir_on_forward_and_backward_stops() {
    let mut limited = inline(IO_MAIN, 1);
    assert_eq!(limited.run_to_in(), report(1, Stop::Limit));
    assert_eq!(limited.machine().dir, Dir::Forward);

    let mut backward = inline(IO_MAIN, 100);
    assert_eq!(backward.run_to_out(), report(4, Stop::Out(3)));
    assert_eq!(backward.machine().dir, Dir::Forward);
    assert_eq!(backward.run_to_rout(), report(0, Stop::Out(3)));
    assert_eq!(backward.machine().dir, Dir::Forward);
}

#[test]
fn ins_and_outs_list_all_sites_including_multiple_labels_and_empty_programs() {
    let mut session = inline(IO_MAIN, 100);
    assert_eq!(ok(&mut session, "ins"), IN_SITES);
    assert_eq!(ok(&mut session, "outs"), OUT_SITES);

    let mut multi = inline(MULTI_LABEL, 100);
    assert_eq!(ok(&mut multi, "ins"), "pc=0 (alpha, beta) | IN_EXCH r1\n");
    assert_eq!(
        ok(&mut multi, "outs"),
        "pc=1 (delta, gamma) | OUT_COMMIT r1\n"
    );

    let mut plain = inline(IO_PLAIN, 100);
    assert_eq!(ok(&mut plain, "ins"), "no ins\n");
    assert_eq!(ok(&mut plain, "outs"), "no outs\n");

    let mut empty = inline(".regs 8\n", 100);
    assert_eq!(ok(&mut empty, "ins"), "no ins\n");
    assert_eq!(ok(&mut empty, "outs"), "no outs\n");
}
