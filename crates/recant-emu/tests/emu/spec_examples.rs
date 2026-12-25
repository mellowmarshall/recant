//! Conformance with the three example programs of `spec/isa/isa.bend` and
//! the example laws of `spec/isa/LAWS.bend` (`example_runs`,
//! `example_back`, `example_call_runs`, `example_call_back`,
//! `example_nest_runs`, `example_nest_back`).
//!
//! The expected words are `ex_prog`, `call_prog` and `nest_prog` as the Bend
//! 2 reference evaluates them (each word printed as a `U32` by running
//! `isa.bend`'s definitions once); the start and end machines are the laws'
//! `boot`, `call_boot` and `nest_boot` states.

use std::path::PathBuf;

use recant_emu::asm::assemble;
use recant_emu::encoding::encode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::{run, step};

/// `ex_prog()`, evaluated by Bend 2.
const EX_PROG: [u32; 6] = [337641477, 1145110525, 71368704, 337707007, 1075904509, 0];

/// `call_prog()`, evaluated by Bend 2.
const CALL_PROG: [u32; 14] = [
    337641475, 400556039, 1541406720, 400556043, 400556036, 1541406720, 400556040, 0, 0,
    1541406720, 71368704, 400556036, 333447168, 1541406720,
];

/// `nest_prog()`, evaluated by Bend 2.
const NEST_PROG: [u32; 22] = [
    337641475, 400556035, 1541406720, 400556046, 0, 1541406720, 71368704, 398458881, 1006501888,
    400556039, 1541406720, 400556043, 1006501888, 398524415, 400556043, 333447168, 1541406720,
    1541406720, 73531392, 400556036, 333447168, 1541406720,
];

fn words(file: &str) -> Vec<u32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("programs")
        .join(file);
    let src = std::fs::read_to_string(path).expect("program source");
    assemble(&src).expect("assembles").machine.prog.to_vec()
}

/// `boot`/`call_boot`/`nest_boot`: registers and park flags zero (32 each),
/// 4 zero data words, BR 0, no input or output; `regs` gives r1, r2, r3.
fn boot(prog: &[u32], dir: Dir, pc: u32, regs: [u32; 3]) -> Machine {
    let mut m = Machine::new(prog.to_vec(), 32, 4);
    m.dir = dir;
    m.pc = pc;
    m.regs[1..4].copy_from_slice(&regs);
    m
}

#[test]
fn assembled_examples_are_the_spec_words() {
    assert_eq!(words("ex_loop.s"), EX_PROG);
    assert_eq!(words("ex_call.s"), CALL_PROG);
    assert_eq!(words("ex_nest.s"), NEST_PROG);
}

/// One law pair: `n` steps forward from the start give the end; `n` steps
/// backward from the end give the start. One more step stops: forward on
/// the HALT, backward on the PC before 0.
fn law_pair(prog: &[u32], n: u64, pc: u32, end: [u32; 3]) {
    let start_f = boot(prog, Dir::Forward, 0, [0; 3]);
    let end_f = boot(prog, Dir::Forward, pc, end);
    assert_eq!(run(n, Res::Run(start_f)), Res::Run(end_f.clone()));
    let start_b = boot(prog, Dir::Backward, 0, [0; 3]);
    let end_b = boot(prog, Dir::Backward, pc, end);
    assert_eq!(run(n, Res::Run(end_b)), Res::Run(start_b.clone()));

    let mut m = end_f.clone();
    assert_eq!(step(&mut m), Err(Trap::THalt));
    assert_eq!(m, end_f);
    let mut m = start_b.clone();
    assert_eq!(step(&mut m), Err(Trap::TPc));
    assert_eq!(m, start_b);
    assert_eq!(
        run(n + 5, Res::Run(boot(prog, Dir::Forward, 0, [0; 3]))),
        Res::Stop(Trap::THalt, end_f)
    );
}

#[test]
fn example_runs_and_back() {
    law_pair(&EX_PROG, 21, 5, [0, 15, 0]);
}

#[test]
fn example_call_runs_and_back() {
    law_pair(&CALL_PROG, 19, 7, [3, 6, 0]);
}

#[test]
fn example_nest_runs_and_back() {
    law_pair(&NEST_PROG, 23, 4, [3, 3, 3]);
}

/// The assembled `.s` files start where the laws start.
#[test]
fn assembled_examples_boot_like_the_spec() {
    for (file, prog) in [
        ("ex_loop.s", &EX_PROG[..]),
        ("ex_call.s", &CALL_PROG),
        ("ex_nest.s", &NEST_PROG),
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("programs")
            .join(file);
        let p = assemble(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(p.machine, boot(prog, Dir::Forward, 0, [0; 3]), "{file}");
    }
}

/// The v0.1 instructions as the Bend 2 reference evaluates them:
/// `encode(IRotl{r(1), r(5)})`, `encode(IRotr{r(31), r(31)})` and
/// `encode(ISltux{r(3), r(4), r(5)})`; `rotlk(8, lit(0x12345678))`,
/// `rotrk(31, lit(0x80000000))` and `ltu(lit(1), lit(0xffffffff))`.
#[test]
fn v01_words_and_values_are_the_spec_values() {
    let r = |n| Reg::new(n).unwrap();
    assert_eq!(encode(Instr::Rotl { d: r(1), sh: r(5) }), 2015363392);
    assert_eq!(
        encode(Instr::Rotr {
            d: r(31),
            sh: r(31)
        }),
        2145388480
    );
    assert_eq!(
        encode(Instr::Sltux {
            d: r(3),
            a: r(4),
            b: r(5)
        }),
        2154047488
    );
    // one forward step of each; r1 starts at `x` (ROTL, ROTR) or 0 (SLTUX)
    for (i, x, (a, b), want) in [
        (
            Instr::Rotl { d: r(1), sh: r(8) },
            0x1234_5678,
            (0, 0),
            878082066,
        ),
        (Instr::Rotr { d: r(1), sh: r(31) }, 0x8000_0000, (0, 0), 1),
        (
            Instr::Sltux {
                d: r(1),
                a: r(2),
                b: r(3),
            },
            0,
            (1, 0xffff_ffff),
            1,
        ),
    ] {
        let mut m = boot(&[encode(i), 0], Dir::Forward, 0, [x, a, b]);
        assert_eq!(step(&mut m), Ok(()), "{i:?}");
        assert_eq!(m.regs[1], want, "{i:?}");
    }
}
