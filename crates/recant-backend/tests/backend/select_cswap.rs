//! `!!c` boolean select `CSWAP` lowering, distinct-register guards, and
//! in-place constant-offset `fresh` selection (#696).

use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile_mem};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::lower::lower;
use recant_mir::wf;

fn build_mem(src: &str, msize: u32) -> (recant_mir::ir::Module, Compiled) {
    let p = recant_syntax::parse(src).expect("parses");
    let m = lower(&p).expect("lowers");
    let c = wf::check(&m).expect("well formed");
    let compiled = compile_mem(&c, msize).expect("compiles");
    (m, compiled)
}

fn assert_cswaps_distinct(compiled: &Compiled, label: &str) {
    for &w in &compiled.program.machine.prog {
        if let Instr::Cswap { c, a, b } = decode(w) {
            assert!(
                a.bits() != 0 && b.bits() != 0 && a != b && c != a && c != b,
                "{label}: invalid CSWAP {c}, {a}, {b}:\n{}",
                compiled.asm
            );
        }
    }
}

fn check_agrees(m: &recant_mir::ir::Module, compiled: &Compiled, starts: &[Vec<u32>], label: &str) {
    let c = wf::check(m).expect("well formed");
    assert_cswaps_distinct(compiled, label);
    for s in starts {
        for (dir, edir) in [
            (Dir::Forward, EmuDir::Forward),
            (Dir::Backward, EmuDir::Backward),
        ] {
            let want = run(&c, dir, 4, 0, s).unwrap_or_else(|e| panic!("{label} {dir:?}: {e:?}"));
            let got = compiled.run(compiled.load(s, edir), 100_000);
            assert_eq!(got, Outcome::Done(want), "{label} {dir:?} start={s:x?}");
        }
    }
}

#[test]
fn double_not_select_emits_direct_cswap_and_guards_aliased_registers() {
    // 1. Positive: `!!c` general select (both commutative orders), `a == 0`,
    //    and `(!!c) * a` / `a * (!!c)` zero-false-arm forms emit `CSWAP`
    //    directly on `c`'s register with zero `MAC`/`SLTUX`/`NEG`/`ANDX`.
    let src = "a b c d1 d2 d3 d4 d5
procedure main
  d1 ^= b ^ ((!!c) * (a ^ b));
  d2 ^= ((a ^ b) * (!!c)) ^ b;
  d3 ^= b ^ ((!!c) * (0 ^ b));
  d4 ^= (!!c) * a;
  d5 ^= a * (!!c)
";
    let (checked, compiled) = build_mem(src, 0);
    assert!(
        compiled.asm.contains("CSWAP r3,"),
        "expected direct CSWAP on c (r3):\n{}",
        compiled.asm
    );
    for forbidden in ["MAC ", "SLTUX ", "NEG ", "ANDX "] {
        assert!(
            !compiled.asm.contains(forbidden),
            "unexpected {forbidden} in !!c CSWAP lowering:\n{}",
            compiled.asm
        );
    }
    let starts: Vec<Vec<u32>> = [0u32, 1, 2, 7, 0x8000_0000, u32::MAX]
        .into_iter()
        .map(|cv| vec![0x1234_5678, 0x9abc_def0, cv, 11, 22, 33, 44, 55])
        .collect();
    check_agrees(&checked, &compiled, &starts, "double_not_cswap");

    // 2. Positive: `!!(a < b)` unwraps to boolean inner: `CSWAP` for general
    //    select, `NEG + ANDX` for zero-false-arm, plain `SLTUX` for `!!(a < b)`,
    //    with no redundant `SLTUX ..., r0, ...` (including `!(bool == bool)`).
    let cmp_src = "a b x d1 d2 d3 d4
procedure main
  d1 ^= b ^ ((!!(a < b)) * (a ^ b));
  d2 ^= (!!(a < b)) * x;
  d3 ^= !!(a < b);
  d4 ^= !((a < b) == (a >> 31))
";
    let (checked, compiled) = build_mem(cmp_src, 0);
    assert!(
        compiled.asm.contains("CSWAP "),
        "expected CSWAP:\n{}",
        compiled.asm
    );
    assert!(
        compiled.asm.contains("ANDX "),
        "expected ANDX:\n{}",
        compiled.asm
    );
    assert!(
        !compiled.asm.contains("MAC "),
        "unexpected MAC:\n{}",
        compiled.asm
    );
    assert!(
        !compiled
            .asm
            .lines()
            .any(|line| line.contains("SLTUX ") && line.contains(", r0,")),
        "must not emit redundant SLTUX with r0:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 0, 99, 1, 2, 3, 4],
        vec![3, 9, 0xdead_beef, 1, 2, 3, 4],
        vec![9, 3, 0xdead_beef, 1, 2, 3, 4],
        vec![u32::MAX, 0, 7, 1, 2, 3, 4],
        vec![0x8000_0000, 0xffff_ffff, 7, 1, 2, 3, 4],
    ];
    check_agrees(&checked, &compiled, &starts, "double_not_bool_inner");

    // 3. Negative / fallback: aliased registers (`rc == ra`, `rc == rb`,
    //    `ra == rb`, `sx == 0 && rc == rb`, `(!!a) * a`) must never emit
    //    invalid `CSWAP` with repeated registers and must remain exact.
    let alias_src = "a b c d1 d2 d3 d4 d5
procedure main
  d1 ^= b ^ ((!!a) * (a ^ b));
  d2 ^= b ^ ((!!b) * (a ^ b));
  d3 ^= a ^ ((!!c) * (a ^ a));
  d4 ^= b ^ ((!!b) * (0 ^ b));
  d5 ^= (!!a) * a
";
    let (checked, compiled) = build_mem(alias_src, 0);
    assert!(
        !compiled.asm.contains("MAC "),
        "unexpected MAC:\n{}",
        compiled.asm
    );
    assert!(
        compiled.asm.contains("ANDX "),
        "expected NEG+ANDX fallback for (!!a) * a:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 0, 0, 1, 2, 3, 4, 5],
        vec![1, 0, 1, 1, 2, 3, 4, 5],
        vec![0, 3, 2, 1, 2, 3, 4, 5],
        vec![5, 7, 0, 1, 2, 3, 4, 5],
        vec![u32::MAX, 0x8000_0001, 9, 1, 2, 3, 4, 5],
    ];
    check_agrees(&checked, &compiled, &starts, "aliased_cswap_fallback");

    // 4. Memory/parked module + spilled `Mode::Keep` with `!!c` selects.
    let mem_src = "a b c d1 d2
procedure main
  d1 ^= b ^ ((!!c) * (a ^ b));
  d2 ^= (!!c) * a;
  d1 <=> m[0]
";
    let (checked, compiled) = build_mem(mem_src, 4);
    assert!(
        compiled.asm.contains("CSWAP "),
        "expected CSWAP in mem module:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![10, 20, 0, 1, 2, 100, 0, 0, 0],
        vec![10, 20, 1, 1, 2, 100, 0, 0, 0],
        vec![10, 20, 9, 1, 2, 100, 0, 0, 0],
    ];
    check_agrees(&checked, &compiled, &starts, "double_not_cswap_mem");

    let pad: Vec<String> = (0..30).map(|i| format!("w{i}")).collect();
    let keep_expr = "((b ^ ((!!c) * (a ^ b))) ^ (((!!c) * a) ^ ((b ^ ((!!c) * (0 ^ b))) ^ (((!!a) * a) ^ ((a + 1) & ((b + 2) & ((c + 3) & ((a ^ 4) & (b ^ 5)))))))))";
    let keep_src = format!(
        "{} a b c d\nprocedure main\n  d ^= {keep_expr}\n",
        pad.join(" ")
    );
    let (checked, compiled) = build_mem(&keep_src, 0);
    assert!(compiled.layout.is_spilled(), "expected spilled layout");
    assert!(
        compiled.asm.contains("CSWAP "),
        "expected CSWAP in Mode::Keep:\n{}",
        compiled.asm
    );
    let mut s0: Vec<u32> = (0..30).map(|i| 50 + i).collect();
    s0.extend_from_slice(&[7, 19, 0, 3]);
    let mut s1: Vec<u32> = (0..30).map(|i| 50 + i).collect();
    s1.extend_from_slice(&[7, 19, 5, 3]);
    check_agrees(&checked, &compiled, &[s0, s1], "double_not_cswap_keep");
}

#[test]
fn fresh_const_offset_emits_in_place_addi_and_respects_imm_boundaries() {
    // 1. Positive: `base + (x & mask)` in memory access computes `x & mask`
    //    directly into the address temp and adjusts in place with `ADDI`
    //    (only 2 `ANDX` total: compute + uncompute, zero `ADD`/`SUB`).
    let mem_src = "x out
procedure main
  out ^= m[16 + (x & 7)]
";
    let (checked, compiled) = build_mem(mem_src, 32);
    assert_eq!(
        compiled.asm.matches("ANDX ").count(),
        2,
        "expected single compute + uncompute ANDX:\n{}",
        compiled.asm
    );
    assert!(
        compiled.asm.contains("ADDI "),
        "expected in-place ADDI:\n{}",
        compiled.asm
    );
    assert!(
        !compiled.asm.contains("ADD "),
        "unexpected temp-combining ADD:\n{}",
        compiled.asm
    );
    let mut mem_start = vec![0u32; 34];
    for i in 0..32u32 {
        mem_start[2 + i as usize] = i.wrapping_mul(0x1111_1111).wrapping_add(3);
    }
    let mut starts = Vec::new();
    for x in [0u32, 1, 7, 8, 255, u32::MAX] {
        let mut s = mem_start.clone();
        s[0] = x;
        s[1] = 0x5a5a_a5a5;
        starts.push(s);
    }
    check_agrees(&checked, &compiled, &starts, "fresh_const_offset_mem");

    // 2. Positive: `k + e`, `e + k`, `e - k` across fitting edges (±32767 and 0).
    let pos_src = "x y d1 d2 d3 d4 d5 d6 d7
procedure main
  d1 ^= 16 + (x & 255);
  d2 ^= (x & 255) + 32767;
  d3 ^= (x >> 4) - 32767;
  d4 ^= (x ^ y) + 0xffff8001;
  d5 ^= (x | y) - 0xffff8001;
  d6 ^= 0 + (x & 255);
  d7 ^= (x & 255) - 0
";
    let (checked, compiled) = build_mem(pos_src, 0);
    assert!(
        compiled.asm.contains("ADDI "),
        "expected ADDI:\n{}",
        compiled.asm
    );
    assert!(
        !compiled.asm.contains("ADD ") && !compiled.asm.contains("SUB "),
        "in-place ADDI should avoid ADD/SUB:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 0, 1, 2, 3, 4, 5, 6, 7],
        vec![0x7fff, 0x8000, 1, 2, 3, 4, 5, 6, 7],
        vec![0x8000_0000, 0x7fff_ffff, 1, 2, 3, 4, 5, 6, 7],
        vec![u32::MAX, 0x1234_5678, 1, 2, 3, 4, 5, 6, 7],
    ];
    check_agrees(&checked, &compiled, &starts, "fresh_const_offset_pos");

    // 3. Negative / boundary fallback: immediates past ±32767 (32768, -32768,
    //    i32::MIN) must fall back cleanly to `ADD`/`SUB` without `ADDI`.
    let edge_src = "x d1 d2 d3 d4 d5 d6
procedure main
  d1 ^= 32768 + (x & 255);
  d2 ^= (x & 255) - 32768;
  d3 ^= 0x80000000 + (x & 255);
  d4 ^= (x & 255) - 0x80000000;
  d5 ^= 0xffff8000 + (x & 255);
  d6 ^= (x & 255) - 0xffff8000
";
    let (checked, compiled) = build_mem(edge_src, 0);
    assert!(
        !compiled.asm.contains("ADDI "),
        "out-of-range immediates must not emit ADDI:\n{}",
        compiled.asm
    );
    assert!(
        compiled.asm.contains("ADD ") && compiled.asm.contains("SUB "),
        "expected ADD/SUB fallback:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 1, 2, 3, 4, 5, 6],
        vec![255, 1, 2, 3, 4, 5, 6],
        vec![0x8000_0000, 1, 2, 3, 4, 5, 6],
        vec![u32::MAX, 1, 2, 3, 4, 5, 6],
    ];
    check_agrees(&checked, &compiled, &starts, "fresh_const_offset_edges");

    // Non-commutative `k - e` must not take the in-place offset path (it keeps `SUB`).
    let sub_src = "x d\nprocedure main\n  d ^= 16 - (x & 255)\n";
    let (checked, compiled) = build_mem(sub_src, 0);
    assert!(
        compiled.asm.contains("SUB "),
        "non-commutative `k - e` must use SUB:\n{}",
        compiled.asm
    );
    check_agrees(
        &checked,
        &compiled,
        &[vec![0, 1], vec![16, 1], vec![255, 1], vec![u32::MAX, 1]],
        "fresh_const_offset_sub_fallback",
    );
}

#[test]
fn bool_guarded_and_eq_zero_and_rotated_zero_diff() {
    // 1. Positive: boolean-guarded `&` (`!x`, `x == 0`, `x == y`, `x == hi_k`,
    //    `bool ^ 1` in either order) lowers via `SLTUX` with zero `ANDX` and
    //    zero `XORI ..., 1`; `x == 0` / `!(x == 0)` skip copy temps.
    let pos_src = "a b x y d1 d2 d3 d4 d5 d6 d7
procedure main
  d1 ^= (!x) & (a < b);
  d2 ^= (a < b) & (!x);
  d3 ^= (x == 0) & (a < b);
  d4 ^= (x == y) & (a < b);
  d5 ^= (x == 0xffffffff) & (a < b);
  d6 ^= ((a >> 31) ^ 1) & (b >> 31);
  d7 ^= (b >> 31) & (1 ^ (a >> 31))
";
    let (checked, compiled) = build_mem(pos_src, 0);
    assert!(
        !compiled.asm.contains("ANDX "),
        "boolean-guarded `&` should lower via SLTUX without ANDX:\n{}",
        compiled.asm
    );
    assert!(
        !compiled
            .asm
            .lines()
            .any(|l| l.contains("XORI ") && l.ends_with(", 1")),
        "bool ^ 1 guarded `&` should not emit XORI ..., 1:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7],
        vec![1, 5, 0, 0, 1, 2, 3, 4, 5, 6, 7],
        vec![1, 5, 7, 7, 1, 2, 3, 4, 5, 6, 7],
        vec![0x8000_0000, 0xffff_ffff, u32::MAX, 0, 1, 2, 3, 4, 5, 6, 7],
        vec![
            0x7fff_ffff,
            0x8000_0000,
            0x8000_0000,
            0x8000_0000,
            1,
            2,
            3,
            4,
            5,
            6,
            7,
        ],
        vec![0x8000_0000, 0x7fff_ffff, 1, 2, 1, 2, 3, 4, 5, 6, 7],
    ];
    check_agrees(&checked, &compiled, &starts, "bool_guarded_and_pos");

    // 1b. Direct `x == 0` / `!(x == 0)` skip copy temps (`XOR u, x`).
    let eq0_src = "x d1 d2\nprocedure main\n  d1 ^= x == 0;\n  d2 ^= !(x == 0)\n";
    let (checked, compiled) = build_mem(eq0_src, 0);
    assert!(
        !compiled.asm.contains("XOR "),
        "x == 0 and !(x == 0) should not emit XOR copy temp:\n{}",
        compiled.asm
    );
    check_agrees(
        &checked,
        &compiled,
        &[vec![0, 1, 2], vec![1, 1, 2], vec![u32::MAX, 1, 2]],
        "eq_zero_direct",
    );

    // 2. Positive: `zero_diff` on high-half literals emits only one ROTL (compute)
    //    and one ROTR (uncompute) per equality test, instead of two of each.
    let rot_src = "x d1 d2 d3
procedure main
  d1 ^= x == 0x80000000;
  d2 ^= !(x == 0x80000000);
  d3 ^= x == 0x12345678
";
    let (checked, compiled) = build_mem(rot_src, 0);
    assert_eq!(
        compiled.asm.matches("ROTL ").count(),
        3,
        "expected 1 ROTL per high-half equality:\n{}",
        compiled.asm
    );
    assert_eq!(
        compiled.asm.matches("ROTR ").count(),
        3,
        "expected 1 ROTR (uncompute) per high-half equality:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 1, 2, 3],
        vec![0x8000_0000, 1, 2, 3],
        vec![0x1234_5678, 1, 2, 3],
        vec![0x1234_0000, 1, 2, 3],
        vec![0x0000_5678, 1, 2, 3],
        vec![u32::MAX, 1, 2, 3],
    ];
    check_agrees(&checked, &compiled, &starts, "rotated_zero_diff");

    // 3. Negative / fallback: `!!x`, `!(x == y)`, `!0`, non-bool rhs, non-bool
    //    `x ^ 1`, double-negated pairs, and `!!(bool ^ 1)` must stay exact.
    let neg_src = "a b x y d1 d2 d3 d4 d5 d6 d7 d8
procedure main
  d1 ^= (!!x) & (a < b);
  d2 ^= (!(x == y)) & (a < b);
  d3 ^= (!0) & (a < b);
  d4 ^= (!x) & y;
  d5 ^= (x ^ 1) & (a < b);
  d6 ^= !!((a >> 31) ^ 1);
  d7 ^= ((a >> 31) ^ 1) & ((b >> 31) ^ 1);
  d8 ^= (!x) & (!y)
";
    let (checked, compiled) = build_mem(neg_src, 0);
    assert!(
        compiled.asm.contains("ANDX "),
        "non-bool / guarded-out `&` arms must fall back to ANDX:\n{}",
        compiled.asm
    );
    let starts = vec![
        vec![0, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
        vec![0, 1, 1, 1, 1, 2, 3, 4, 5, 6, 7, 8],
        vec![0, 1, 2, 3, 1, 2, 3, 4, 5, 6, 7, 8],
        vec![0, 1, 3, 2, 1, 2, 3, 4, 5, 6, 7, 8],
        vec![
            0x8000_0000,
            0x8000_0001,
            0,
            0xdead_beef,
            1,
            2,
            3,
            4,
            5,
            6,
            7,
            8,
        ],
        vec![
            0x8000_0001,
            0x7fff_ffff,
            u32::MAX,
            u32::MAX,
            1,
            2,
            3,
            4,
            5,
            6,
            7,
            8,
        ],
    ];
    check_agrees(&checked, &compiled, &starts, "bool_guarded_and_fallback");

    // 4. Memory/parked module + spilled `Mode::Keep`.
    let mem_src = "a b x d1 d2
procedure main
  d1 ^= (!x) & (a < b);
  d2 ^= x == 0x80000000;
  d1 <=> m[0]
";
    let (checked, compiled) = build_mem(mem_src, 4);
    let starts = vec![
        vec![1, 5, 0, 1, 2, 99, 0, 0, 0],
        vec![1, 5, 0x8000_0000, 1, 2, 99, 0, 0, 0],
        vec![5, 1, 0, 1, 2, 99, 0, 0, 0],
    ];
    check_agrees(&checked, &compiled, &starts, "bool_guarded_and_mem");

    let pad: Vec<String> = (0..30).map(|i| format!("w{i}")).collect();
    let keep_expr = "(((!x) & (a < b)) ^ ((x == 0x80000000) ^ ((((a >> 31) ^ 1) & (b >> 31)) ^ ((x == 0) ^ ((a + 1) & ((b + 2) & ((x + 3) & ((a ^ 4) & (b ^ 5)))))))))";
    let keep_src = format!(
        "{} a b x d\nprocedure main\n  d ^= {keep_expr}\n",
        pad.join(" ")
    );
    let (checked, compiled) = build_mem(&keep_src, 0);
    assert!(compiled.layout.is_spilled(), "expected spilled layout");
    let mut s0: Vec<u32> = (0..30).map(|i| 10 + i).collect();
    s0.extend_from_slice(&[1, 5, 0, 3]);
    let mut s1: Vec<u32> = (0..30).map(|i| 10 + i).collect();
    s1.extend_from_slice(&[0x8000_0000, 0x8000_0001, 0x8000_0000, 3]);
    check_agrees(&checked, &compiled, &[s0, s1], "bool_guarded_and_keep");
}
