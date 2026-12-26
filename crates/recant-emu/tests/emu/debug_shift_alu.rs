use recant_emu::debug::{RunReport, Session, Stop};
use recant_emu::machine::Trap;

use crate::debug_harness::{inline, ok, snapshot, trapped};

const SHF: &str = "\
.reg r1, 3
        ADDI r6, 1
sl:     SLLX r2, r1, 2
        SRLX r3, r2, 1
        ADDI r6, 1
rl:     ROTL r1, 4
        ROTR r1, 1
        ADDI r6, 1
last:   HALT
";

const SHF_UNREACHED: &str = "\
        ADDI r1, 1
        HALT
dead:   SLLX r2, r1, 3
        SRLX r3, r4, 1
        ROTL r5, 2
        ROTR r6, 7
";

const SHF_OTHERS: &str = "\
        ADDI r1, 1
        SWAP r1, r2
        XOR r3, r2
        HALT
";

const SHF_SITES: &str = "\
pc=1 (sl) | SLLX r2, r1, 2
pc=2 | SRLX r3, r2, 1
pc=4 (rl) | ROTL r1, 4
pc=5 | ROTR r1, 1
";

const ALU_MAIN: &str = "\
.reg r1, 3
        SWAP r6, r7
first:  ADDI r1, 4
        SLLX r2, r1, 1
        XORI r3, 5
mid:    ROTL r1, 1
        SUB r1, r3
        SWAP r6, r7
last:   HALT
";

const ALU_UNREACHED: &str = "\
        ADDI r1, 1
jump:   BRA end
skip:   XOR r2, r1
end:    CBRA jump
        HALT
dead:   MAC r3, r1, r1
        SLTUX r4, r1, r2
";

const ALU_SITES: &str = "\
pc=1 (first) | ADDI r1, 4
pc=3 | XORI r3, 5
pc=5 | SUB r1, r3
";

const DEAD_SITES: &str = "\
pc=0 | ADDI r1, 1
pc=2 (skip) | XOR r2, r1
pc=5 (dead) | MAC r3, r1, r1
pc=6 | SLTUX r4, r1, r2
";

fn shift(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Shift(pc),
    }
}

fn alu(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Alu(pc),
    }
}

fn regs(session: &Session) -> (u32, u32, u32) {
    let regs = &session.machine().regs;
    (regs[1], regs[2], regs[3])
}

#[test]
fn run_to_shift_stops_after_each_of_the_four_shift_words_then_halts() {
    let mut s = inline(SHF, 100);
    assert_eq!(regs(&s), (3, 0, 0));
    assert_eq!(s.run_to_shift(), shift(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(regs(&s), (3, 12, 0));
    assert_eq!(s.run_to_shift(), shift(1, 2));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!(regs(&s), (3, 12, 6));
    assert_eq!(s.run_to_shift(), shift(2, 4));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(regs(&s), (48, 12, 6));
    assert_eq!(s.run_to_shift(), shift(1, 5));
    assert_eq!((s.position(), s.machine().pc), (6, 6));
    assert_eq!(regs(&s), (24, 12, 6));
    assert_eq!(s.run_to_shift(), trapped(1, 7, Trap::THalt));
    assert_eq!(s.run_to_shift(), trapped(0, 7, Trap::THalt));
    assert_eq!((s.position(), s.machine().regs[6]), (7, 3));
    let mut text = inline(SHF, 100);
    assert_eq!(
        ok(&mut text, "shift; shift; shift; shift; shift; shift"),
        "shift at pc=1 (sl) after 2 steps | machine pc=2\n\
         shift at pc=2 after 1 steps | machine pc=3\n\
         shift at pc=4 (rl) after 2 steps | machine pc=5\n\
         shift at pc=5 after 1 steps | machine pc=6\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         stopped: THalt at pc=7 (last) after 0 steps | machine pc=7 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
    let mut others = inline(SHF_OTHERS, 100);
    assert_eq!(others.run_to_shift(), trapped(3, 3, Trap::THalt));
}

#[test]
fn run_to_rshift_undoes_each_shift_word_back_to_the_start() {
    let mut s = inline(SHF, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(7, 7, Trap::THalt));
    assert_eq!(s.run_to_rshift(), shift(2, 5));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(regs(&s), (48, 12, 6));
    assert_eq!(s.run_to_rshift(), shift(1, 4));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(regs(&s), (3, 12, 6));
    assert_eq!(s.run_to_rshift(), shift(2, 2));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(regs(&s), (3, 12, 0));
    assert_eq!(s.run_to_rshift(), shift(1, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!(regs(&s), (3, 0, 0));
    let back = s.run_to_rshift();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_rshift(), inline(SHF, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(SHF, 100);
    assert_eq!(
        ok(&mut text, "c; rshift; rshift; rshift; rshift; rshift"),
        "stopped: THalt at pc=7 (last) after 7 steps | machine pc=7 (last)\n\
         shift at pc=5 after 2 steps | machine pc=5\n\
         shift at pc=4 (rl) after 1 steps | machine pc=4 (rl)\n\
         shift at pc=2 after 2 steps | machine pc=2\n\
         shift at pc=1 (sl) after 1 steps | machine pc=1 (sl)\n\
         start reached after 1 steps at pc=0\n"
    );
    let mut plain = inline("ADDI r1, 1\nHALT\n", 100);
    plain.cont();
    assert_eq!(plain.run_to_rshift().stop, Stop::Start);
}

#[test]
fn each_shift_opcode_alone_is_a_shift_stop_in_both_directions() {
    for (word, reg, value) in [
        ("SLLX r2, r1, 1", 2, 12),
        ("SRLX r2, r1, 1", 2, 3),
        ("ROTL r1, 1", 1, 12),
        ("ROTR r1, 1", 1, 3),
    ] {
        let source = format!(".reg r1, 6\n        ADDI r6, 1\nop:     {word}\n        HALT\n");
        let mut s = inline(&source, 100);
        let before = s.machine().regs[reg];
        assert_eq!(s.run_to_shift(), shift(2, 1), "{word}");
        assert_eq!(s.machine().regs[reg], value, "{word}");
        assert_eq!(s.run_to_shift(), trapped(0, 2, Trap::THalt), "{word}");
        assert_eq!(s.run_to_rshift(), shift(1, 1), "{word}");
        assert_eq!((s.machine().regs[reg], s.position()), (before, 1), "{word}");
        assert_eq!(s.run_to_rshift().stop, Stop::Start, "{word}");
        let mut text = inline(&source, 100);
        assert_eq!(
            ok(&mut text, "shifts; shift; shift; rshift; rshift"),
            format!(
                "pc=1 (op) | {word}\n\
                 shift at pc=1 (op) after 2 steps | machine pc=2\n\
                 stopped: THalt at pc=2 after 0 steps | machine pc=2\n\
                 shift at pc=1 (op) after 1 steps | machine pc=1 (op)\n\
                 start reached after 1 steps at pc=0\n"
            ),
            "{word}"
        );
    }
}

#[test]
fn shifts_lists_every_shift_word_by_pc_with_its_labels() {
    let mut s = inline(SHF, 100);
    assert_eq!(ok(&mut s, "shifts"), SHF_SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "shifts"), SHF_SITES);
    let mut unreached = inline(SHF_UNREACHED, 100);
    let dead = "pc=2 (dead) | SLLX r2, r1, 3\npc=3 | SRLX r3, r4, 1\n\
                pc=4 | ROTL r5, 2\npc=5 | ROTR r6, 7\n";
    assert_eq!(ok(&mut unreached, "shifts"), dead);
    assert_eq!(unreached.run_to_shift(), trapped(1, 1, Trap::THalt));
    assert_eq!(ok(&mut unreached, "shifts"), dead);
    assert_eq!(unreached.run_to_rshift().stop, Stop::Start);
    assert_eq!(ok(&mut inline(SHF_OTHERS, 100), "shifts"), "no shifts\n");
    let found = ok(
        &mut inline(SHF, 100),
        "find SLLX; find SRLX; find ROTL; find ROTR",
    );
    assert_eq!(found, SHF_SITES);
}

#[test]
fn run_to_alu_and_ralu_walk_alu_words_both_ways() {
    let mut s = inline(ALU_MAIN, 100);
    let start = snapshot(&s);
    assert_eq!(s.run_to_alu(), alu(2, 1));
    assert_eq!((s.position(), regs(&s)), (2, (7, 0, 0)));
    assert_eq!(s.run_to_alu(), alu(2, 3));
    assert_eq!((s.position(), regs(&s)), (4, (7, 14, 5)));
    assert_eq!(s.run_to_alu(), alu(2, 5));
    assert_eq!((s.position(), regs(&s)), (6, (9, 14, 5)));
    assert_eq!(s.run_to_alu(), trapped(1, 7, Trap::THalt));
    assert_eq!(s.run_to_alu(), trapped(0, 7, Trap::THalt));
    assert_eq!(s.run_to_ralu(), alu(2, 5));
    assert_eq!((s.position(), regs(&s)), (5, (14, 14, 5)));
    assert_eq!(s.run_to_ralu(), alu(2, 3));
    assert_eq!((s.position(), regs(&s)), (3, (7, 14, 0)));
    assert_eq!(s.run_to_ralu(), alu(2, 1));
    assert_eq!((s.position(), regs(&s)), (1, (3, 0, 0)));
    let back = s.run_to_ralu();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    let mut text = inline(ALU_MAIN, 100);
    assert_eq!(
        ok(&mut text, "alu; alu; alu; alu; ralu; ralu; ralu; ralu"),
        "alu at pc=1 (first) after 2 steps | machine pc=2\n\
         alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
         alu at pc=5 after 2 steps | machine pc=6\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         alu at pc=5 after 2 steps | machine pc=5\n\
         alu at pc=3 after 2 steps | machine pc=3\n\
         alu at pc=1 (first) after 2 steps | machine pc=1 (first)\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn alus_lists_every_alu_word_by_pc_with_its_labels() {
    let mut s = inline(ALU_MAIN, 100);
    assert_eq!(ok(&mut s, "alus"), ALU_SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "alus"), ALU_SITES);
    let mut unreached = inline(ALU_UNREACHED, 100);
    assert_eq!(ok(&mut unreached, "alus"), DEAD_SITES);
    assert_eq!(unreached.run_to_alu(), alu(1, 0));
    assert_eq!(unreached.run_to_alu(), trapped(2, 4, Trap::THalt));
    assert_eq!(unreached.machine().regs[1..5], [1, 0, 0, 0]);
    assert!(ok(&mut unreached, "stats").contains("ops: alu=1 shift=0 branch=2 "));
    assert_eq!(ok(&mut unreached, "alus"), DEAD_SITES);
    assert_eq!(unreached.run_to_ralu(), alu(3, 0));
    assert_eq!(unreached.run_to_ralu(), inline(ALU_UNREACHED, 100).rcont());
}
