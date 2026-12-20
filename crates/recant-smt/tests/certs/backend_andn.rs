//! AND-NOT (#760): the backend selects `x ^= a & (y ^ u32::MAX)` as
//! `x ^= a ^ (a & y)` and `(u ^ u32::MAX) & (y ^ u32::MAX)` as
//! `u32::MAX ^ u ^ y ^ (u & y)`, and `backend_terms::bin(And)` writes the
//! same identities, keeping `u ^ (u & v) <=ᵤ u` in `term_range` (so a
//! masked memory address stays proven in bounds).
//!
//! Tier 1: every pair of an enumerated operand set (plain NOTs, hidden
//! NOTs, `0 - bool`, `bool * u32::MAX`, the `&` identities' constants,
//! nested AND-NOTs) passes the structural check, in a register module and
//! a memory module, and so does `m[5 & (y ^ u32::MAX)]` unguarded; a
//! chain of 24 AND-NOTs stays a linear term (the leaf rule) and chained
//! masked addresses stay unguarded; the
//! real `sha256::compress` and `sha256::round` pass and run like native
//! Rust on FIPS 180-4's `"abc"`; a forged `a ^ (a | y)` is refused.
//! Tier 3: Z3 proves both identities and the bound, refutes the forged
//! identity, and proves the backend certificates of the AND-NOT programs.

use crate::backend_disjoint_or::{abc_words, lemma, run_both, struct_ok};
use crate::sha256_rv32::native;
use crate::support::{prove, z3};
use recant_backend::{Compiled, compile_mem};
use recant_mir::ir::{BinOp, Dir, Expr, Module, ShiftOp, Value};
use recant_mir::lower::lower;
use recant_mir::wf::{self, Checked};
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::backend_struct;
use recant_smt::backend_terms::{T, expr, term_max};
use recant_smt::cert::Outcome;
use recant_smt::sim_backend;

const MAX: &str = "4294967295";

/// The operands: each shape the matcher or a structural `&` identity
/// treats apart.
fn operands() -> Vec<String> {
    [
        "v",
        "0",
        "1",
        "5",
        "M",
        "(v << 1)",
        "(!v)",
        "(y ^ M)",
        "(M ^ x)",
        "((v << 1) ^ M)",
        "((!v) ^ M)",
        "(0 - (p < q))",
        "((p < q) * M)",
        "((0 - (p < q)) ^ 0)",
        "(p ^ (q ^ M))",
        "((v ^ 5) ^ M)",
        "(x & (x ^ M))",
        "((x ^ M) & (y ^ M))",
        "(((0 - (p < q)) ^ M) & (y ^ M))",
        "((x & (y ^ M)) & (v ^ M))",
        "(((x ^ M) & (y ^ M)) & (v ^ M))",
        "((5 & (y ^ M)) & (x ^ M))",
    ]
    .iter()
    .map(|s| s.replace('M', MAX))
    .collect()
}

const VARS: &str = "p q v x y d";

/// `(x ^ MAX) & (y ^ MAX)` and `a & (y ^ MAX)` with a memory read.
fn single() -> String {
    format!("a y d\nprocedure main\n  d ^= a & (y ^ {MAX})\n")
}

fn double() -> String {
    format!("x y d\nprocedure main\n  d ^= (x ^ {MAX}) & (y ^ {MAX})\n")
}

fn address() -> String {
    format!("y d\nprocedure main\n  d ^= m[5 & (y ^ {MAX})]\n")
}

fn stops() -> String {
    format!(
        "a y x d e\nprocedure main\n  d ^= a & (y ^ {MAX});\n  e ^= (x ^ {MAX}) & (y ^ {MAX});\n  d <=> m[1]\n"
    )
}

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

fn checked(m: &Module) -> Checked<'_> {
    wf::check(m).expect("well formed")
}

/// `src` compiled with `msize` words of memory and passed by the
/// structural check.
fn passes(src: &str, msize: u32) -> Compiled {
    let m = module(src);
    let c = checked(&m);
    let p = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{e}\n{src}"));
    backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{e}\n{src}\n{}", p.asm));
    p
}

#[test]
fn every_enumerated_andn_pair_passes_the_structural_check() {
    let ops = operands();
    for a in &ops {
        for b in &ops {
            let src = format!("{VARS}\nprocedure main\n  d ^= {a} & {b}");
            passes(&format!("{src}\n"), 0);
            // and in a memory module, where the stop discipline runs
            passes(&format!("{src};\n  d <=> m[0]\n"), 2);
        }
    }
    passes(&address(), 6);
    passes(&stops(), 4);
    passes(&single(), 0);
    passes(&double(), 0);
    // the masked address is below 6 in `term_range`, so its read is
    // unguarded (no stub `EXCH`)
    let p = passes(&address(), 6);
    assert!(!p.asm.contains("EXCH"), "{}", p.asm);
}

/// The nodes of `t`.
fn size(t: &T) -> usize {
    1 + match t {
        T::Const(_) | T::Atom(_) => 0,
        T::Sum(_, v) => v.iter().map(|(x, _)| size(x)).sum(),
        T::Xor(_, v) => v.iter().map(size).sum(),
        T::Bin(_, a, b) | T::Rot(_, a, b) => size(a) + size(b),
        T::Mux(c, a, b) => size(c) + size(a) + size(b),
        T::Not(a) | T::Shift(_, a, _) => size(a),
    }
}

#[test]
fn a_chain_of_andns_stays_linear_and_passes() {
    // B1: `a & !y0 & ... & !y23`, `a` plain or itself a NOT; each level
    // rewritten would double the term
    const N: u32 = 24;
    let val = |i: u32| Box::new(Expr::Val(Value(i)));
    let not = |e: Box<Expr>| Box::new(Expr::Bin(BinOp::Xor, e, Box::new(Expr::Lit(u32::MAX))));
    let ys: Vec<String> = (0..N).map(|i| format!("y{i}")).collect();
    for (head, head_e) in [
        ("a".to_string(), val(0)),
        (format!("(x ^ {MAX})"), not(val(1))),
    ] {
        // the term: a is value 0, x value 1, y_i value 2 + i
        let e = (0..N).fold(head_e, |acc, i| {
            Box::new(Expr::Bin(BinOp::And, acc, not(val(2 + i))))
        });
        let t = expr(&e, &|v| Some(T::Atom(v.0))).expect("a term");
        assert!(size(&t) <= 8 * N as usize, "{head}: {} nodes", size(&t));
        let chain = ys
            .iter()
            .fold(head.clone(), |acc, y| format!("({acc} & ({y} ^ {MAX}))"));
        let body = format!("a x {} d\nprocedure main\n  d ^= {chain}", ys.join(" "));
        let start = std::time::Instant::now();
        passes(&format!("{body}\n"), 0);
        passes(&format!("{body};\n  d <=> m[0]\n"), 2);
        println!(
            "{head}: {} nodes, checked in {:?}",
            size(&t),
            start.elapsed()
        );
    }
}

#[test]
fn chained_masked_addresses_stay_unguarded() {
    // B2: the outer `& !z` of a rewritten (non-leaf) operand stays `&`, so
    // `term_range` keeps the inner bound
    for (src, msize) in [
        (
            format!("y z d\nprocedure main\n  d ^= m[(5 & (y ^ {MAX})) & (z ^ {MAX})]\n"),
            6,
        ),
        (
            format!("x y z d\nprocedure main\n  d ^= m[((x & 5) & (y ^ {MAX})) & (z ^ {MAX})]\n"),
            6,
        ),
        (
            format!(
                "a b y z d\nprocedure main\n  d ^= m[(((a & 1) + (b & 3)) & (y ^ {MAX})) & (z ^ {MAX})]\n"
            ),
            5,
        ),
    ] {
        let p = passes(&src, msize);
        assert!(!p.asm.contains("EXCH"), "guarded:\n{src}\n{}", p.asm);
    }
}

#[test]
fn backend_terms_write_andn_and_keep_its_bound() {
    let atom = |v: Value| Some(T::Atom(v.0));
    let val = |i: u32| Box::new(Expr::Val(Value(i)));
    let lit = |k: u32| Box::new(Expr::Lit(k));
    let not = |e: Box<Expr>| Box::new(Expr::Bin(BinOp::Xor, e, lit(u32::MAX)));
    let and = |a: Box<Expr>, b: Box<Expr>| Expr::Bin(BinOp::And, a, b);
    // `5 & !y` is `5 ^ (5 & y)`, at most 5
    let t = expr(&and(lit(5), not(val(0))), &atom).expect("a term");
    assert!(matches!(&t, T::Xor(5, v) if v.len() == 1), "{t:?}");
    assert_eq!(term_max(&t), 5);
    // `(y >> 28) & !d` is at most 15, in either order
    let hi = || Box::new(Expr::Shift(ShiftOp::Right, val(0), 28));
    for e in [and(hi(), not(val(1))), and(not(val(1)), hi())] {
        let t = expr(&e, &atom).expect("a term");
        assert!(matches!(&t, T::Xor(0, v) if v.len() == 2), "{t:?}");
        assert_eq!(term_max(&t), 15);
    }
    // `!y & !d` is `MAX ^ y ^ d ^ (y & d)`
    let t = expr(&and(not(val(0)), not(val(1))), &atom).expect("a term");
    assert!(matches!(&t, T::Xor(u32::MAX, v) if v.len() == 3), "{t:?}");
}

#[test]
fn a_forged_andn_rewrite_is_refused() {
    let m = module(&single());
    let forged = compile_mem(
        &checked(&module("a y d\nprocedure main\n  d ^= a ^ (a | y)\n")),
        0,
    )
    .expect("compiles");
    backend_struct::check(&checked(&m), &forged).expect_err("a forged rewrite");
    // the true rewrite is the program's own code
    let own = compile_mem(
        &checked(&module("a y d\nprocedure main\n  d ^= a ^ (a & y)\n")),
        0,
    )
    .expect("compiles");
    backend_struct::check(&checked(&m), &own).expect("the rewrite itself");
}

#[test]
fn real_sha256_kernels_pass_and_run_like_native() {
    let (_, l) = crate::sha256_rv32::both(crate::sha256_rv32::rv32_ir());
    struct_ok("sha256::compress", &l);
    assert_eq!(
        crate::sha256_rv32::digest(&l, b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let ir = crate::beachhead_12::ir_rv32(0);
    let (_, _, l) = crate::beachhead_12::both(ir, "sha256", "round");
    let p = struct_ok("sha256::round", &l);
    let w = abc_words();
    let k = [0x428a_2f98u32, 0x7137_4491];
    let mut state = [
        0x6a09_e667u32,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let wr = l.memory.as_ref().expect("wrapped data memory");
    let c = wf::check(&wr.module).expect("checked");
    let base = wr.memory.arrays[0].base as usize;
    let vars = wr.module.vars.len();
    for t in 0..2 {
        let kw = k[t].wrapping_add(w[t]);
        let mut start = wr.store(&l, &[kw]);
        let mut mem = vec![0u32; wr.msize() as usize];
        mem[base..base + 8].copy_from_slice(&state);
        start.extend_from_slice(&mem);
        native::round(&mut state, kw);
        let end = recant_mir::interp::run(&c, Dir::Forward, 64, 64, &start).expect("runs");
        assert_eq!(end[vars + base..vars + base + 8], state, "round {t}");
        run_both(&p, &start, &end, "round");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn andn_identities_prove_and_the_forged_one_is_refuted() {
    let z3 = z3();
    for c in [
        lemma(
            "and-not",
            &["a", "y"],
            "(= (bvand a (bvxor #xffffffff y)) (bvxor a (bvand a y)))",
        ),
        lemma(
            "nor",
            &["x", "y"],
            "(= (bvand (bvxor #xffffffff x) (bvxor #xffffffff y)) (bvxor #xffffffff x y (bvand x y)))",
        ),
        lemma(
            "and-not bound",
            &["x", "y"],
            "(bvule (bvxor x (bvand x y)) x)",
        ),
    ] {
        assert_eq!(
            prove(&z3, &c).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            c.name
        );
    }
    let forged = lemma(
        "forged and-not",
        &["a", "y"],
        "(= (bvand a (bvxor #xffffffff y)) (bvxor a (bvor a y)))",
    );
    assert!(matches!(
        prove(&z3, &forged).expect("z3").outcome,
        Outcome::Refuted(_)
    ));
    for (label, src, msize) in [
        ("single", single(), 0),
        ("double", double(), 0),
        ("address", address(), 6),
    ] {
        let m = module(&src);
        let c = checked(&m);
        let p = compile_mem(&c, msize).expect("compiles");
        for cert in [
            backend(&c, &p, label).expect("backend"),
            backend_back(&p, label).expect("backend-back"),
            sim_backend::backend(&c, &p, label).expect("backend-sim"),
        ] {
            assert_eq!(
                prove(&z3, &cert).expect("z3").outcome,
                Outcome::Proved,
                "{label} {:?}",
                cert.claim
            );
        }
    }
}
