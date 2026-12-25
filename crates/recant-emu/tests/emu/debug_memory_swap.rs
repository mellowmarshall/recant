use recant_emu::debug::{RunReport, Session, Stop};
use recant_emu::machine::Trap;

use crate::debug_harness::{inline, ok, snapshot, trapped};

const MEM: &str = "\
.mem 4
.data 0, 7, 9
        ADDI r1, 1
ex:     EXCH r2, [r1]
        ADDI r3, 1
        MXOR r4, [r0]
mx:     MXOR r5, [r1]
        ADDI r3, 1
last:   HALT
";

const MEM_HORIZON: &str = "\
        ADDI r1, 1
        EXCH r2, [r0]
        BURN r3
        MXOR r4, [r0]
        HALT
";

const MEM_UNREACHED: &str = "\
        ADDI r1, 1
        HALT
dead:   EXCH r2, [r1]
        MXOR r3, [r0]
";

const MEM_SITES: &str = "\
pc=1 (ex) | EXCH r2, [r1]
pc=3 | MXOR r4, [r0]
pc=4 (mx) | MXOR r5, [r1]
";

const SWP: &str = "\
.reg r1, 5
.reg r2, 7
        ADDI r6, 1
sw:     SWAP r1, r2
        ADDI r3, 1
        CSWAP r3, r1, r2
cs:     CSWAP r4, r1, r2
        ADDI r6, 1
last:   HALT
";

const SWP_HORIZON: &str = "\
        ADDI r1, 1
        SWAP r1, r2
        BURN r3
        CSWAP r1, r4, r5
        HALT
";

const SWP_UNREACHED: &str = "\
        ADDI r1, 1
        HALT
dead:   SWAP r2, r1
        CSWAP r3, r4, r5
";

const SWP_SITES: &str = "\
pc=1 (sw) | SWAP r1, r2
pc=3 | CSWAP r3, r1, r2
pc=4 (cs) | CSWAP r4, r1, r2
";

const PLAIN: &str = "\
        ADDI r1, 1
        HALT
";

const JUMP: &str = "\
        SWAPBR r1
        HALT
";

fn memory(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Memory(pc),
    }
}

fn swap(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Swap(pc),
    }
}

fn pair(session: &Session) -> (u32, u32) {
    (session.machine().regs[1], session.machine().regs[2])
}

#[test]
fn run_to_memory_stops_after_each_exch_and_mxor_then_halts() {
    let mut s = inline(MEM, 100);
    assert_eq!(s.machine().mem[..2], [7, 9]);
    assert_eq!(s.run_to_memory(), memory(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!((s.machine().regs[2], s.machine().mem[1]), (9, 0));
    assert_eq!(s.run_to_memory(), memory(2, 3));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!((s.machine().regs[3], s.machine().regs[4]), (1, 7));
    assert_eq!(s.run_to_memory(), memory(1, 4));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(s.machine().regs[5], 0);
    assert_eq!(s.run_to_memory(), trapped(1, 6, Trap::THalt));
    assert_eq!(s.run_to_memory(), trapped(0, 6, Trap::THalt));
    assert_eq!((s.position(), s.machine().regs[3]), (6, 2));
    let mut text = inline(MEM, 100);
    assert_eq!(
        ok(&mut text, "memory; memory; memory; memory; memory"),
        "memory at pc=1 (ex) after 2 steps | machine pc=2\n\
         memory at pc=3 after 2 steps | machine pc=4 (mx)\n\
         memory at pc=4 (mx) after 1 steps | machine pc=5\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         stopped: THalt at pc=6 (last) after 0 steps | machine pc=6 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_memory(), trapped(1, 1, Trap::THalt));
}

#[test]
fn run_to_rmemory_undoes_each_mxor_and_exch_back_to_the_start() {
    let mut s = inline(MEM, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(6, 6, Trap::THalt));
    assert_eq!(s.run_to_rmemory(), memory(2, 4));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(s.run_to_rmemory(), memory(1, 3));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!((s.machine().regs[4], s.machine().regs[2]), (0, 9));
    assert_eq!(s.run_to_rmemory(), memory(2, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!((s.machine().regs[2], s.machine().mem[1]), (0, 9));
    let back = s.run_to_rmemory();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_rmemory(), inline(MEM, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(MEM, 100);
    assert_eq!(
        ok(&mut text, "c; rmemory; rmemory; rmemory; rmemory"),
        "stopped: THalt at pc=6 (last) after 6 steps | machine pc=6 (last)\n\
         memory at pc=4 (mx) after 2 steps | machine pc=4 (mx)\n\
         memory at pc=3 after 1 steps | machine pc=3\n\
         memory at pc=1 (ex) after 2 steps | machine pc=1 (ex)\n\
         start reached after 1 steps at pc=0\n"
    );
    let mut plain = inline(PLAIN, 100);
    plain.cont();
    assert_eq!(plain.run_to_rmemory().stop, Stop::Start);
}

#[test]
fn mems_lists_every_exch_and_mxor_by_pc_with_its_labels() {
    let mut s = inline(MEM, 100);
    assert_eq!(ok(&mut s, "mems"), MEM_SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "mems"), MEM_SITES);
    let mut unreached = inline(MEM_UNREACHED, 100);
    let dead = "pc=2 (dead) | EXCH r2, [r1]\npc=3 | MXOR r3, [r0]\n";
    assert_eq!(ok(&mut unreached, "mems"), dead);
    assert_eq!(unreached.run_to_memory(), trapped(1, 1, Trap::THalt));
    assert_eq!(ok(&mut unreached, "mems"), dead);
    assert_eq!(ok(&mut inline(PLAIN, 100), "mems"), "no memory ops\n");
    assert_eq!(
        ok(&mut inline(MEM_HORIZON, 100), "mems"),
        "pc=1 | EXCH r2, [r0]\npc=3 | MXOR r4, [r0]\n"
    );
    assert_eq!(
        ok(&mut inline(MEM, 100), "find EXCH; find MXOR"),
        "pc=1 (ex) | EXCH r2, [r1]\npc=3 | MXOR r4, [r0]\npc=4 (mx) | MXOR r5, [r1]\n"
    );
}

#[test]
fn run_to_swap_stops_after_a_swap_and_each_cswap_taken_or_not_then_halts() {
    let mut s = inline(SWP, 100);
    assert_eq!(pair(&s), (5, 7));
    assert_eq!(s.run_to_swap(), swap(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(pair(&s), (7, 5));
    assert_eq!(s.run_to_swap(), swap(2, 3));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!((s.machine().regs[3], pair(&s)), (1, (5, 7)));
    assert_eq!(s.run_to_swap(), swap(1, 4));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!((s.machine().regs[4], pair(&s)), (0, (5, 7)));
    assert_eq!(s.run_to_swap(), trapped(1, 6, Trap::THalt));
    assert_eq!(s.run_to_swap(), trapped(0, 6, Trap::THalt));
    assert_eq!((s.position(), s.machine().regs[6]), (6, 2));
    let mut text = inline(SWP, 100);
    assert_eq!(
        ok(&mut text, "swap; swap; swap; swap; swap"),
        "swap at pc=1 (sw) after 2 steps | machine pc=2\n\
         swap at pc=3 after 2 steps | machine pc=4 (cs)\n\
         swap at pc=4 (cs) after 1 steps | machine pc=5\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         stopped: THalt at pc=6 (last) after 0 steps | machine pc=6 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_swap(), trapped(1, 1, Trap::THalt));
    let mut jump = inline(JUMP, 100);
    assert_eq!(jump.run_to_swap(), trapped(1, 1, Trap::THalt));
}

#[test]
fn run_to_rswap_undoes_each_cswap_and_the_swap_back_to_the_start() {
    let mut s = inline(SWP, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(6, 6, Trap::THalt));
    assert_eq!(s.run_to_rswap(), swap(2, 4));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(pair(&s), (5, 7));
    assert_eq!(s.run_to_rswap(), swap(1, 3));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!((s.machine().regs[3], pair(&s)), (1, (7, 5)));
    assert_eq!(s.run_to_rswap(), swap(2, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!((s.machine().regs[3], pair(&s)), (0, (5, 7)));
    let back = s.run_to_rswap();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_rswap(), inline(SWP, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(SWP, 100);
    assert_eq!(
        ok(&mut text, "c; rswap; rswap; rswap; rswap"),
        "stopped: THalt at pc=6 (last) after 6 steps | machine pc=6 (last)\n\
         swap at pc=4 (cs) after 2 steps | machine pc=4 (cs)\n\
         swap at pc=3 after 1 steps | machine pc=3\n\
         swap at pc=1 (sw) after 2 steps | machine pc=1 (sw)\n\
         start reached after 1 steps at pc=0\n"
    );
    let mut plain = inline(PLAIN, 100);
    plain.cont();
    assert_eq!(plain.run_to_rswap().stop, Stop::Start);
}

#[test]
fn swaps_lists_every_swap_and_cswap_by_pc_with_its_labels() {
    let mut s = inline(SWP, 100);
    assert_eq!(ok(&mut s, "swaps"), SWP_SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "swaps"), SWP_SITES);
    let mut unreached = inline(SWP_UNREACHED, 100);
    let dead = "pc=2 (dead) | SWAP r2, r1\npc=3 | CSWAP r3, r4, r5\n";
    assert_eq!(ok(&mut unreached, "swaps"), dead);
    assert_eq!(unreached.run_to_swap(), trapped(1, 1, Trap::THalt));
    assert_eq!(ok(&mut unreached, "swaps"), dead);
    assert_eq!(ok(&mut inline(PLAIN, 100), "swaps"), "no swaps\n");
    assert_eq!(ok(&mut inline(JUMP, 100), "swaps"), "no swaps\n");
    assert_eq!(
        ok(&mut inline(SWP_HORIZON, 100), "swaps"),
        "pc=1 | SWAP r1, r2\npc=3 | CSWAP r1, r4, r5\n"
    );
    assert_eq!(
        ok(&mut inline(SWP, 100), "find SWAP; find CSWAP"),
        SWP_SITES
    );
}
