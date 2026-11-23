//! Disjoint-bit `|` split into exclusive-ors (#751): `x ^= a | b` with no
//! bit 1 in both `a` and `b` selects as `x ^= a ^ b` (`a | b == a ^ b`),
//! so a rotation idiom or a byte swap needs no `ORX` and no temporary. An
//! `|` whose parts can share a bit keeps its `ORX`.

use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::lower::lower;
use recant_mir::wf;

fn build(src: &str) -> (Module, Compiled) {
    let p = recant_syntax::parse(src).expect("parses");
    let m = lower(&p).expect("lowers");
    let c = wf::check(&m).expect("well formed");
    let compiled = compile(&c).expect("compiles");
    (m, compiled)
}

fn count(asm: &str, mnemonic: &str) -> usize {
    asm.lines()
        .filter(|l| l.split_whitespace().next() == Some(mnemonic))
        .count()
}

/// The program equals the R-MIR interpreter forward and backward.
fn agrees(m: &Module, compiled: &Compiled, label: &str) {
    let c = wf::check(m).expect("well formed");
    let words = [
        0u32,
        1,
        0x8000_0000,
        u32::MAX,
        0x1234_5678,
        0xdead_beef,
        0x0f0f_0f0f,
    ];
    for x in words {
        let s = vec![x, 0x5a5a_5a5a];
        for (dir, edir) in [
            (Dir::Forward, EmuDir::Forward),
            (Dir::Backward, EmuDir::Backward),
        ] {
            let want = run(&c, dir, 4, 0, &s).unwrap_or_else(|e| panic!("{label}: {e:?}"));
            let got = compiled.run(compiled.load(&s, edir), 10_000);
            assert_eq!(got, Outcome::Done(want), "{label} {dir:?} x={x:#x}");
        }
    }
}

/// `src` with `|` selects to exactly the code of `src` with `^`.
fn splits_like_xor(or_src: &str, label: &str) -> Compiled {
    let (m, or) = build(or_src);
    let (_, xor) = build(&or_src.replace('|', "^"));
    assert_eq!(or.asm, xor.asm, "{label}: not the code of `^`");
    assert_eq!(count(&or.asm, "ORX"), 0, "{label}:\n{}", or.asm);
    agrees(&m, &or, label);
    or
}

#[test]
fn rotation_idiom_selects_two_shifts_and_no_orx() {
    let c = splits_like_xor(
        "x d\nprocedure main\n  d ^= (x << 25) | (x >> 7)\n",
        "rotate",
    );
    assert_eq!(count(&c.asm, "SLLX"), 1, "{}", c.asm);
    assert_eq!(count(&c.asm, "SRLX"), 1, "{}", c.asm);
    let (_, plain) = build("x d\nprocedure main\n  skip\n");
    assert_eq!(
        c.program.machine.prog.len(),
        plain.program.machine.prog.len() + 2,
        "two words, no temporary:\n{}",
        c.asm
    );
}

#[test]
fn byte_swap_splits_all_three_ors() {
    let c = splits_like_xor(
        "x d\nprocedure main\n  d ^= (((x << 24) | ((x & 65280) << 8)) | ((x >> 8) & 65280)) | (x >> 24)\n",
        "bswap",
    );
    // the four parts go into d: two by `SLLX d`, one by `ANDX d`, one by `SRLX d`
    let into_d = |m: &str| {
        c.asm
            .lines()
            .filter(|l| l.trim_start().starts_with(&format!("{m} r2,")))
            .count()
    };
    assert_eq!(
        (into_d("SLLX"), into_d("ANDX"), into_d("SRLX")),
        (2, 1, 1),
        "{}",
        c.asm
    );
}

#[test]
fn overlapping_shifts_keep_orx() {
    let (m, c) = build("x d\nprocedure main\n  d ^= (x << 16) | (x >> 15)\n");
    assert_eq!(count(&c.asm, "ORX"), 1, "bit 16 can be in both:\n{}", c.asm);
    agrees(&m, &c, "overlap");
    // and the split would be wrong: bit 16 is x's bit 0 in x << 16 and its
    // bit 31 in x >> 15
    let (x, d) = (0x8000_0001u32, 0);
    let (_, xor) = build("x d\nprocedure main\n  d ^= (x << 16) ^ (x >> 15)\n");
    let s = vec![x, d];
    let (Outcome::Done(o), Outcome::Done(e)) = (
        c.run(c.load(&s, EmuDir::Forward), 10_000),
        xor.run(xor.load(&s, EmuDir::Forward), 10_000),
    ) else {
        panic!("runs");
    };
    assert_ne!(o, e, "`|` and `^` differ on x = {x:#x}");
}
