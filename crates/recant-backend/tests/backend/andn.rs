//! AND-NOT (#760): `x ^= a & (y ^ u32::MAX)` selects as `XOR x, a; ANDX x,
//! a, y` (`a & !y == a ^ (a & y)`), with no temporary for `!y` and no
//! `XORHI`/`XORI 0xffff`; `(u ^ u32::MAX) & (y ^ u32::MAX)` selects as
//! `u32::MAX ^ u ^ y ^ (u & y)`. Shapes the structural check would not
//! write the same way keep their `ANDX` of a computed temporary.

use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::lower::lower;
use recant_mir::wf;

const MAX: &str = "4294967295";

fn build(src: &str, msize: u32) -> (Module, Compiled) {
    let p = recant_syntax::parse(src).expect("parses");
    let m = lower(&p).expect("lowers");
    let c = wf::check(&m).expect("well formed");
    let compiled = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{e}\n{src}"));
    (m, compiled)
}

fn count(asm: &str, mnemonic: &str) -> usize {
    asm.lines()
        .filter(|l| l.split_whitespace().next() == Some(mnemonic))
        .count()
}

/// The mnemonics of `asm`, in order.
fn mnemonics(asm: &str) -> Vec<&str> {
    asm.lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter(|w| w.chars().all(|c| c.is_ascii_uppercase()))
        .collect()
}

const WORDS: [u32; 7] = [
    0,
    1,
    0x8000_0000,
    u32::MAX,
    0x1234_5678,
    0xdead_beef,
    0x0f0f_0f0f,
];

/// The program equals the R-MIR interpreter forward and backward from
/// every start: `vars` variables over [`WORDS`], then `msize` zero words.
fn agrees(m: &Module, compiled: &Compiled, vars: usize, msize: u32, label: &str) {
    let c = wf::check(m).expect("well formed");
    for (i, x) in WORDS.iter().enumerate() {
        let mut s: Vec<u32> = (0..vars)
            .map(|j| WORDS[(i + 3 * j) % WORDS.len()] ^ (j as u32).wrapping_mul(0x9e37_79b9))
            .collect();
        s[0] = *x;
        s.extend((0..msize).map(|k| k.wrapping_mul(0x0101_0101) ^ 0x5a));
        for (dir, edir) in [
            (Dir::Forward, EmuDir::Forward),
            (Dir::Backward, EmuDir::Backward),
        ] {
            let want = run(&c, dir, 4, 0, &s).unwrap_or_else(|e| panic!("{label}: {e:?}"));
            let got = compiled.run(compiled.load(&s, edir), 100_000);
            assert_eq!(got, Outcome::Done(want), "{label} {dir:?} start={s:x?}");
        }
    }
}

#[test]
fn single_not_selects_xor_and_andx_in_both_orders() {
    for (label, e) in [
        ("a & !y", format!("a & (y ^ {MAX})")),
        ("!y & a", format!("({MAX} ^ y) & a")),
    ] {
        let src = format!("a y d\nprocedure main\n  d ^= {e}\n");
        let (m, c) = build(&src, 0);
        assert_eq!(mnemonics(&c.asm), ["XOR", "ANDX"], "{label}:\n{}", c.asm);
        assert_eq!(count(&c.asm, "XORI") + count(&c.asm, "ROTL"), 0);
        agrees(&m, &c, 3, 0, label);
    }
}

#[test]
fn double_not_selects_four_instructions_in_order() {
    let src = format!("x y d\nprocedure main\n  d ^= (x ^ {MAX}) & (y ^ {MAX})\n");
    let (m, c) = build(&src, 0);
    let body: Vec<&str> = c.asm.lines().map(str::trim).collect();
    assert!(
        body.contains(&"XOR r3, r1") && body.contains(&"XOR r3, r2"),
        "{}",
        c.asm
    );
    assert!(body.contains(&"ANDX r3, r1, r2"), "{}", c.asm);
    assert_eq!(
        mnemonics(&c.asm),
        // `XORHI 0xffff` is `ROTL 16; XORI 0xffff; ROTR 16`
        ["XOR", "ROTL", "XORI", "ROTR", "XORI", "XOR", "ANDX"],
        "{}",
        c.asm
    );
    agrees(&m, &c, 3, 0, "double");
}

#[test]
fn self_andn_is_zero_like_r_mir() {
    for e in [
        format!("x & (x ^ {MAX})"),
        format!("(x ^ {MAX}) & (x ^ {MAX})"),
    ] {
        let src = format!("x d\nprocedure main\n  d ^= {e}\n");
        let (m, c) = build(&src, 0);
        agrees(&m, &c, 2, 0, &e);
    }
}

#[test]
fn andn_in_a_memory_module_keeps_the_stop_discipline() {
    let src = format!(
        "a y x d e\nprocedure main\n  d ^= a & (y ^ {MAX});\n  e ^= (x ^ {MAX}) & (y ^ {MAX});\n  d <=> m[1]\n"
    );
    let (m, c) = build(&src, 4);
    assert_eq!(count(&c.asm, "ANDX"), 2, "{}", c.asm);
    agrees(&m, &c, 5, 4, "memory");
}

#[test]
fn a_masked_address_stays_unguarded() {
    let src = format!("y d\nprocedure main\n  d ^= m[5 & (y ^ {MAX})]\n");
    let (m, c) = build(&src, 6);
    // the guarded rule's stub `EXCH`es its bound; the unguarded one has none
    assert_eq!(count(&c.asm, "EXCH"), 0, "unguarded:\n{}", c.asm);
    assert_eq!(count(&c.asm, "MXOR"), 1, "unguarded MXOR:\n{}", c.asm);
    agrees(&m, &c, 2, 6, "address");
    // address 5 is out of a 5-word memory: the same read is guarded
    let (_, c) = build(&src, 5);
    assert!(count(&c.asm, "EXCH") > 0, "guarded:\n{}", c.asm);
}

#[test]
fn guarded_shapes_fall_back_and_agree() {
    let src = format!(
        "a b y d e f g\nprocedure main\n  d ^= (0 - (b < a)) & (y ^ {MAX});\n  e ^= a & ((y ^ 5) ^ {MAX});\n  f ^= 0 & (y ^ {MAX});\n  g ^= {MAX} & (y ^ {MAX})\n"
    );
    let (m, c) = build(&src, 0);
    agrees(&m, &c, 7, 0, "fallback");
}

#[test]
fn chained_andns_agree_and_a_chained_address_stays_unguarded() {
    // only the innermost AND-NOT is over leaves; the outer ones keep `ANDX`
    let src = format!(
        "a x y z w d e\nprocedure main\n  d ^= ((a & (y ^ {MAX})) & (z ^ {MAX})) & (w ^ {MAX});\n  e ^= ((x ^ {MAX}) & (y ^ {MAX})) & (z ^ {MAX})\n"
    );
    let (m, c) = build(&src, 0);
    agrees(&m, &c, 7, 0, "chain");
    let src = format!("y z d\nprocedure main\n  d ^= m[(5 & (y ^ {MAX})) & (z ^ {MAX})]\n");
    let (m, c) = build(&src, 6);
    assert_eq!(count(&c.asm, "EXCH"), 0, "unguarded:\n{}", c.asm);
    agrees(&m, &c, 3, 6, "chained address");
}
