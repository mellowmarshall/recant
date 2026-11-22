//! Structural and Z3 certificate checks for `!!c` boolean select `CSWAP`
//! lowering and in-place constant-offset `fresh` selection (#696).

use crate::support::z3;
use recant_backend::compile_mem;
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::backend_struct;
use recant_smt::cert::{Outcome, prove};
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_rules;
use recant_smt::lift_struct;
use recant_smt::llvm_ir;
use recant_smt::sim_backend;

const SELECT_IR: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
define noundef i32 @sel_i1_all(i1 noundef %c, i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %g = select i1 %c, i32 %a, i32 %b
  %zt = select i1 %c, i32 0, i32 %b
  %zf = select i1 %c, i32 %a, i32 0
  %cmp = icmp ult i32 %a, %b
  %m1 = select i1 %cmp, i32 %g, i32 %zt
  %m2 = select i1 %cmp, i32 %zf, i32 %b
  %out = xor i32 %m1, %m2
  ret i32 %out
}

define noundef i32 @sel_aliased(i1 noundef %c, i1 noundef %a) unnamed_addr {
start:
  %r1 = select i1 %c, i1 %c, i1 %a
  %r2 = select i1 %c, i1 %a, i1 %c
  %r3 = select i1 %c, i1 %c, i1 false
  %r4 = select i1 %c, i1 false, i1 %c
  %x1 = xor i1 %r1, %r2
  %x2 = xor i1 %r3, %r4
  %x = xor i1 %x1, %x2
  %out = zext i1 %x to i32
  ret i32 %out
}

define noundef i32 @sel_const_arms(i1 noundef %c, i32 noundef %a, i32 noundef %b) unnamed_addr {
start:
  %cmp = icmp slt i32 %a, %b
  %eq = select i1 %c, i32 42, i32 42
  %sat = select i1 %cmp, i32 2147483647, i32 -2147483648
  %all = select i1 %c, i32 -1, i32 0
  %inv = select i1 %cmp, i32 0, i32 -1
  %bit1 = select i1 %c, i32 1, i32 0
  %bit0 = select i1 %cmp, i32 0, i32 1
  %p2 = select i1 %c, i32 17, i32 1
  %hi = select i1 %cmp, i32 1073741824, i32 0
  %gen = select i1 %c, i32 32, i32 16
  %n8 = select i1 %c, i8 -1, i8 0
  %n8z = zext i8 %n8 to i32
  %n16 = select i1 %cmp, i16 -1, i16 0
  %n16z = zext i16 %n16 to i32
  %x1 = xor i32 %eq, %sat
  %x2 = xor i32 %all, %inv
  %x3 = xor i32 %bit1, %bit0
  %x4 = xor i32 %p2, %hi
  %x5 = xor i32 %gen, %n8z
  %y1 = xor i32 %x1, %x2
  %y2 = xor i32 %x3, %x4
  %y3 = xor i32 %x5, %n16z
  %z1 = xor i32 %y1, %y2
  %out = xor i32 %z1, %y3
  ret i32 %out
}
"#;

const BOOL_EQ_SRC: &str = "a b x y d1 d2 d3 d4 d5 d6 d7 d8 d9 d10 d11 d12 d13
procedure main
  d1 ^= (!x) & (a < b);
  d2 ^= (x == 0) & (a < b);
  d3 ^= (x == y) & (a < b);
  d4 ^= (x == 0xffffffff) & (a < b);
  d5 ^= ((a >> 31) ^ 1) & (b >> 31);
  d6 ^= (b >> 31) & (1 ^ (a >> 31));
  d7 ^= x == 0;
  d8 ^= !(x == 0);
  d9 ^= x == 0x80000000;
  d10 ^= !(x == 0x80000000);
  d11 ^= ((a >> 31) ^ 1) & ((b >> 31) ^ 1);
  d12 ^= !!((a >> 31) ^ 1);
  d13 ^= (x == x) & (a < b);
  d1 ^= (!x) & (!y);
  d2 ^= x * (y == y)
";

const OFFSET_SRC: &str = "x y d1 d2 d3 d4 d5 d6
procedure main
  d1 ^= 16 + (x & 255);
  d2 ^= (x & 255) + 32767;
  d3 ^= (x >> 4) - 32767;
  d4 ^= (x ^ y) + 0xffff8001;
  d5 ^= 32768 + (x & 255);
  d6 ^= (x & 255) - 0x80000000
";

const MEM_OFFSET_SRC: &str = "x out
procedure main
  out ^= m[16 + (x & 7)]
";

#[test]
fn select_cswap_and_fresh_const_offset_pass_structural_checks() {
    for sym in ["sel_i1_all", "sel_aliased", "sel_const_arms"] {
        let l = recant_lift::lift(SELECT_IR, sym).unwrap_or_else(|e| panic!("{sym}: {e}"));
        let f = llvm_ir::read(SELECT_IR, sym).unwrap_or_else(|e| panic!("{sym}: {e}"));
        lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{sym} lift-struct: {e}"));
        let c = l.checked().expect("checked");
        let p = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{sym} compile: {e}"));
        backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{sym} backend-struct: {e}"));
    }

    for (label, src, msize) in [
        ("offset", OFFSET_SRC, 0),
        ("mem_offset", MEM_OFFSET_SRC, 32),
        ("bool_eq", BOOL_EQ_SRC, 0),
    ] {
        let parsed = recant_syntax::parse(src).expect("parses");
        let m = lower(&parsed).expect("lowers");
        let c = wf::check(&m).expect("wf");
        let p = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{label}: {e}"));
        backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{label} backend-struct: {e}"));
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn select_cswap_and_fresh_const_offset_prove_in_z3_and_refute_corrupt_select() {
    let solver = z3();

    // 1. Lift rule lemmas, whole-run lift, and whole-run + sim backend certs
    //    prove for `i1` selects (general, a == 0, b == 0, multi-use cmp, aliased,
    //    and constant-constant arm simplifications including narrow i8/i16).
    for sym in ["sel_i1_all", "sel_aliased", "sel_const_arms"] {
        let l = recant_lift::lift(SELECT_IR, sym).expect("lifts");
        let f = llvm_ir::read(SELECT_IR, sym).expect("reads");
        let rep = lift_struct::check(&f, &l).expect("lift-struct");
        for lemma in &rep.lemmas {
            let v = prove(&solver, lemma).expect("z3");
            assert_eq!(v.outcome, Outcome::Proved, "{sym} lemma {}", lemma.name);
        }
        let c = l.checked().expect("checked");
        let lift_cert = cert_lift::lift(&f, &c, &Io::of(&l), sym).expect("lift cert");
        assert_eq!(
            prove(&solver, &lift_cert).expect("z3").outcome,
            Outcome::Proved,
            "{sym} whole-run lift"
        );
        let p = recant_backend::compile(&c).expect("compiles");
        for cert in [
            backend(&c, &p, sym).expect("backend"),
            backend_back(&p, sym).expect("backend-back"),
            sim_backend::backend(&c, &p, sym).expect("backend-sim"),
            sim_backend::backend_back(&c, &p, sym).expect("backend-back-sim"),
        ] {
            assert_eq!(
                prove(&solver, &cert).expect("z3").outcome,
                Outcome::Proved,
                "{sym} {:?}",
                cert.claim
            );
        }
    }

    // 2. Backend whole-run and sim certs prove for in-place `ADDI` offsets
    //    (both fitting ±32767 and boundary fallback ±32768 / i32::MIN, plus memory)
    //    and boolean-guarded `SLTUX` / `Eq`-zero / rotated `zero_diff`.
    for (label, src, msize) in [
        ("offset", OFFSET_SRC, 0),
        ("mem_offset", MEM_OFFSET_SRC, 32),
        ("bool_eq", BOOL_EQ_SRC, 0),
    ] {
        let parsed = recant_syntax::parse(src).expect("parses");
        let m = lower(&parsed).expect("lowers");
        let c = wf::check(&m).expect("wf");
        let p = compile_mem(&c, msize).expect("compiles");
        for cert in [
            backend(&c, &p, label).expect("backend"),
            backend_back(&p, label).expect("backend-back"),
            sim_backend::backend(&c, &p, label).expect("backend-sim"),
            sim_backend::backend_back(&c, &p, label).expect("backend-back-sim"),
        ] {
            assert_eq!(
                prove(&solver, &cert).expect("z3").outcome,
                Outcome::Proved,
                "{label} {:?}",
                cert.claim
            );
        }
    }

    // 3. `rmir_word` `select_ite`, `flag_scaled`, and `flag(!!x)` equal plain
    //    bit-vector semantics in Z3 for arbitrary 32-bit `c` and boolean compares.
    {
        use crate::support::solved;
        use recant_mir::ir::Dir;
        use recant_smt::rmir::{Target, encode};
        use recant_smt::smtlib::{Script, Sort, app, eq, ite, lit, mul, not};
        let src = "c a b out1 out2 out3 out4 out5 out6 out7 out8
procedure main
  out1 ^= b ^ ((!!c) * (a ^ b));
  out2 ^= b ^ ((!!(a < b)) * (a ^ b));
  out3 ^= 0 - (!!c);
  out4 ^= 0 - (!c);
  out5 ^= 0x80000000 ^ (0 - (!!(a < b)));
  out6 ^= 1 ^ ((!!c) << 4);
  out7 ^= !!(a < b);
  out8 ^= 1 ^ (a < b)
";
        let p = recant_syntax::parse(src).expect("parses");
        let m = lower(&p).expect("lowers");
        let checked = wf::check(&m).expect("checked");
        let mut s = Script::new();
        let vars: Vec<String> = [
            "c0", "a0", "b0", "o1", "o2", "o3", "o4", "o5", "o6", "o7", "o8",
        ]
        .iter()
        .map(|n| s.declare(n, Sort::Bv(32)))
        .collect();
        let run = encode(&mut s, &checked, Target::Main, Dir::Forward, &vars).expect("encodes");
        let plain_not = |x: &str| ite(&eq(x, &lit(32, 0)), &lit(32, 1), &lit(32, 0));
        let diff = app("bvxor", &["a0", "b0"]);
        let nnc = plain_not(&plain_not("c0"));
        let cmp = ite(&app("bvult", &["a0", "b0"]), &lit(32, 1), &lit(32, 0));
        let nncmp = plain_not(&plain_not(&cmp));
        let p1 = app(
            "bvxor",
            &["o1", &app("bvxor", &["b0", &mul(32, &nnc, &diff)])],
        );
        let p2 = app(
            "bvxor",
            &["o2", &app("bvxor", &["b0", &mul(32, &nncmp, &diff)])],
        );
        let p3 = app("bvxor", &["o3", &app("bvsub", &[&lit(32, 0), &nnc])]);
        let p4 = app(
            "bvxor",
            &["o4", &app("bvsub", &[&lit(32, 0), &plain_not("c0")])],
        );
        let p5 = app(
            "bvxor",
            &[
                "o5",
                &app(
                    "bvxor",
                    &[&lit(32, 0x8000_0000), &app("bvsub", &[&lit(32, 0), &nncmp])],
                ),
            ],
        );
        let p6 = app(
            "bvxor",
            &[
                "o6",
                &app("bvxor", &[&lit(32, 1), &app("bvshl", &[&nnc, &lit(32, 4)])]),
            ],
        );
        let p7 = app("bvxor", &["o7", &nncmp]);
        let p8 = app("bvxor", &["o8", &app("bvxor", &[&lit(32, 1), &cmp])]);
        s.assert(&not(&app(
            "and",
            &[
                &eq(&run.store[3], &p1),
                &eq(&run.store[4], &p2),
                &eq(&run.store[5], &p3),
                &eq(&run.store[6], &p4),
                &eq(&run.store[7], &p5),
                &eq(&run.store[8], &p6),
                &eq(&run.store[9], &p7),
                &eq(&run.store[10], &p8),
            ],
        )));
        s.raw("(check-sat)");
        assert_eq!(
            solved(s.text()).expect("z3").stdout.trim(),
            "unsat",
            "rmir_word select_ite/flag_scaled/flag(!!x) disagrees with plain bit-vector semantics"
        );
    }

    // 4. Negative control: a corrupted `select` rule (swapping arms) is refuted by Z3.
    let f = llvm_ir::read(SELECT_IR, "sel_i1_all").expect("reads");
    let sel_ins = f.blocks[0]
        .insts
        .iter()
        .find(|i| matches!(i.kind, llvm_ir::Kind::Select(..)))
        .expect("select inst");
    let mut bad = lift_rules::matched(sel_ins).expect("matched");
    let xs = lift_rules::placeholders(&bad.args);
    bad.template =
        lift_rules::Template::Expr(recant_lift::ops::select_args(&xs[0], &xs[2], &xs[1]));
    let bad_lemma = lift_rules::lemma(sel_ins, &bad).expect("bad lemma");
    assert!(
        matches!(
            prove(&solver, &bad_lemma).expect("z3").outcome,
            Outcome::Refuted(_)
        ),
        "corrupted select rule must be refuted by Z3"
    );
}
