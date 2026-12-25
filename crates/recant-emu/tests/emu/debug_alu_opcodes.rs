use recant_emu::debug::{RunReport, Stop};
use recant_emu::machine::Trap;

use crate::debug_harness::{inline, ok, snapshot, trapped};

const ALU_ALL: &str = "\
.reg r1, 3
.reg r2, 5
        SWAP r6, r7
first:  ADD r1, r2
        SUB r1, r2
        XOR r3, r1
        SLLX r4, r1, 1
mid:    NEG r3
        ADDI r5, 7
        XORI r5, 2
        ANDX r6, r1, r2
        ORX r7, r1, r2
        MAC r8, r1, r2
        SLTUX r9, r1, r2
last:   HALT
";

const ALU_OTHERS: &str = "\
.reg r1, 3
        SLLX r2, r1, 1
        SWAP r1, r2
        EXCH r3, [r4]
        PARK r5
jump:   BRA end
        HALT
end:    CBRA jump
        HALT
";

const ALU_PLAIN: &str = "\
.reg r1, 3
        SLLX r2, r1, 1
        SWAP r1, r2
        HALT
";

const ALL_SITES: &str = "\
pc=1 (first) | ADD r1, r2
pc=2 | SUB r1, r2
pc=3 | XOR r3, r1
pc=5 (mid) | NEG r3
pc=6 | ADDI r5, 7
pc=7 | XORI r5, 2
pc=8 | ANDX r6, r1, r2
pc=9 | ORX r7, r1, r2
pc=10 | MAC r8, r1, r2
pc=11 | SLTUX r9, r1, r2
";

const ALL_STOPS: [(u64, u32); 10] = [
    (2, 1),
    (1, 2),
    (1, 3),
    (2, 5),
    (1, 6),
    (1, 7),
    (1, 8),
    (1, 9),
    (1, 10),
    (1, 11),
];

fn alu(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Alu(pc),
    }
}

#[test]
fn all_ten_alu_opcodes_stop_in_both_directions_and_match_the_stats_count() {
    let mut s = inline(ALU_ALL, 100);
    let start = snapshot(&s);
    for (steps, pc) in ALL_STOPS {
        assert_eq!(s.run_to_alu(), alu(steps, pc), "pc={pc}");
    }
    assert_eq!(s.run_to_alu(), trapped(0, 12, Trap::THalt));
    let r = &s.machine().regs;
    assert_eq!(r[1..10], [3, 5, 3u32.wrapping_neg(), 6, 5, 1, 7, 15, 1]);
    let stats = ok(&mut s, "stats");
    assert!(
        stats.contains("ops: alu=10 shift=1 branch=0 memory=0 swap=1 "),
        "{stats}"
    );
    let mut undone = Vec::new();
    loop {
        let report = s.run_to_ralu();
        match report.stop {
            Stop::Alu(pc) => undone.push((report.steps, pc)),
            stop => {
                assert_eq!((report.steps, stop), (1, Stop::Start));
                break;
            }
        }
    }
    assert_eq!(
        undone,
        [
            (1, 11),
            (1, 10),
            (1, 9),
            (1, 8),
            (1, 7),
            (1, 6),
            (1, 5),
            (2, 3),
            (1, 2),
            (1, 1)
        ]
    );
    assert_eq!(snapshot(&s), start);
    let mut text = inline(ALU_ALL, 100);
    let shown = ok(&mut text, &["alu"; 11].join("; "));
    let lines: Vec<_> = shown.lines().collect();
    assert_eq!(lines.len(), 11);
    for (line, site) in lines.iter().zip(ALL_SITES.lines()) {
        let (at, word) = site.split_once(" | ").unwrap();
        assert!(line.starts_with(&format!("alu at {at} after ")), "{line}");
        let mnemonic = word.split(' ').next().unwrap();
        assert!(ok(&mut text, &format!("find {mnemonic}")).contains(site));
    }
    assert_eq!(
        lines[10],
        "stopped: THalt at pc=12 (last) after 0 steps | machine pc=12 (last)"
    );
    assert_eq!(ok(&mut inline(ALU_ALL, 100), "alus"), ALL_SITES);
    let found = ok(
        &mut inline(ALU_ALL, 100),
        "find ADD; find SUB; find XOR; find NEG; find ADDI; find XORI; \
         find ANDX; find ORX; find MAC; find SLTUX",
    );
    assert_eq!(found, ALL_SITES);
}

#[test]
fn each_alu_opcode_alone_is_an_alu_stop_in_both_directions() {
    for (word, reg, value) in [
        ("ADD r3, r1", 3, 6),
        ("SUB r3, r1", 3, 6u32.wrapping_neg()),
        ("XOR r3, r1", 3, 6),
        ("NEG r1", 1, 6u32.wrapping_neg()),
        ("ADDI r3, 7", 3, 7),
        ("XORI r3, 7", 3, 7),
        ("ANDX r3, r1, r2", 3, 2),
        ("ORX r3, r1, r2", 3, 7),
        ("MAC r3, r1, r2", 3, 18),
        ("SLTUX r3, r2, r1", 3, 1),
    ] {
        let source =
            format!(".reg r1, 6\n.reg r2, 3\n        SWAP r6, r7\nop:     {word}\n        HALT\n");
        let mut s = inline(&source, 100);
        let before = s.machine().regs[reg];
        assert_eq!(s.run_to_alu(), alu(2, 1), "{word}");
        assert_eq!(s.machine().regs[reg], value, "{word}");
        assert_ne!(value, before, "{word}");
        assert_eq!(s.run_to_alu(), trapped(0, 2, Trap::THalt), "{word}");
        assert_eq!(s.run_to_ralu(), alu(1, 1), "{word}");
        assert_eq!((s.machine().regs[reg], s.position()), (before, 1), "{word}");
        assert_eq!(s.run_to_ralu().stop, Stop::Start, "{word}");
        let mut text = inline(&source, 100);
        assert_eq!(
            ok(&mut text, "alus; alu; alu; ralu; ralu; stats"),
            format!(
                "pc=1 (op) | {word}\n\
                 alu at pc=1 (op) after 2 steps | machine pc=2\n\
                 stopped: THalt at pc=2 after 0 steps | machine pc=2\n\
                 alu at pc=1 (op) after 1 steps | machine pc=1 (op)\n\
                 start reached after 1 steps at pc=0\n\
                 forward steps: 2\n\
                 backward steps: 2\n\
                 executed steps: 4\n\
                 ops: alu=2 shift=0 branch=0 memory=0 swap=2 park=0 io=0 burn=0 control=0\n"
            ),
            "{word}"
        );
    }
}

#[test]
fn words_outside_the_alu_family_are_not_alu_stops() {
    for (word, family) in [
        ("SLLX r2, r1, 1", "shift"),
        ("SRLX r2, r1, 1", "shift"),
        ("ROTL r1, 1", "shift"),
        ("ROTR r1, 1", "shift"),
        ("SWAP r1, r2", "swap"),
        ("CSWAP r1, r2, r3", "swap"),
        ("EXCH r3, [r4]", "memory"),
        ("MXOR r3, [r4]", "memory"),
        ("PARK r5", "park"),
        ("BURN r5", "burn"),
    ] {
        let source = format!(".reg r1, 6\nop:     {word}\n        HALT\n");
        let mut s = inline(&source, 100);
        assert_eq!(s.run_to_alu(), trapped(1, 1, Trap::THalt), "{word}");
        let stats = ok(&mut s, "stats");
        assert!(stats.contains("ops: alu=0 "), "{word}: {stats}");
        assert!(stats.contains(&format!(" {family}=1")), "{word}: {stats}");
        assert_eq!(ok(&mut s, "alus"), "no alu ops\n", "{word}");
        if family != "burn" {
            let back = s.run_to_ralu();
            assert_eq!((back.steps, back.stop), (1, Stop::Start), "{word}");
        }
    }
    let mut others = inline(ALU_OTHERS, 100);
    assert_eq!(others.run_to_alu(), trapped(6, 7, Trap::THalt));
    let stats = ok(&mut others, "stats");
    assert!(
        stats.contains("ops: alu=0 shift=1 branch=2 memory=1 swap=1 park=1 "),
        "{stats}"
    );
    let back = others.run_to_ralu();
    assert_eq!((back.steps, back.stop), (6, Stop::Start));
    assert_eq!(ok(&mut inline(ALU_OTHERS, 100), "alus"), "no alu ops\n");
    let mut plain = inline(ALU_PLAIN, 100);
    assert_eq!(plain.run_to_alu(), trapped(2, 2, Trap::THalt));
    assert_eq!(plain.run_to_ralu().stop, Stop::Start);
    assert_eq!(ok(&mut inline(ALU_PLAIN, 100), "alus"), "no alu ops\n");
}
