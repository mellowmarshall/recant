//! Disjoint-bit `|` as `^` (#751): the backend selects `x ^= a | b` as
//! `x ^= a ^ b` when no bit can be 1 in both, and `backend_terms` writes
//! that `|` as `^` by the trusted mask `backend_terms_bits::possible_bits`.
//!
//! Tier 1: the structural check passes the rotation idiom, the byte swap,
//! the A1 and A2 regressions (a `!!` that strips to a 0/1 sum; products
//! with a 0/1 or 0 factor) and the real kernels; an overlapping `|` stays
//! `|`, and a forged split of it is refused; `sha256::round` and
//! `sha256::schedule_step` run like native Rust on FIPS 180-4's `"abc"`.
//! Tier 3: Z3 proves each mask transfer function and the disjointness
//! theorem, refutes the overlapping near miss, and proves the backend
//! certificates of the split programs.

use crate::sha256_rv32::native;
use crate::support::{prove, z3};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_backend::{Compiled, compile, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::{BinOp, Dir, Expr, Module, ShiftOp, Value};
use recant_mir::lower::lower;
use recant_mir::wf::{self, Checked};
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::backend_struct;
use recant_smt::backend_terms::{T, expr, op_code};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::sim_backend;

const ROTATE: &str = "x d\nprocedure main\n  d ^= (x << 25) | (x >> 7)\n";
const BSWAP: &str = "x d\nprocedure main\n  d ^= (((x << 24) | ((x & 65280) << 8)) | ((x >> 8) & 65280)) | (x >> 24)\n";
/// A1: `!!(1 - (y >> 31))` strips to a sum that is 0 or 1 (mask 1 only
/// through `term_max`), disjoint from `x << 1`.
const A1: &str = "x y d\nprocedure main\n  d ^= (!!(1 - (y >> 31))) | (x << 1)\n";
/// A2: products with a 0/1 factor keep the other's mask; `u32::MAX * b`
/// (a sum in `backend_terms`) and `(x & 0) * y` stay `ORX`.
const A2: &str = "x y z d e f\nprocedure main\n  d ^= ((y >> 31) * (x << 4)) | (z & 15);\n  e ^= (4294967295 * (y >> 31)) | (x << 1);\n  f ^= ((x & 0) * y) | z\n";
const OVERLAP: &str = "x d\nprocedure main\n  d ^= (x << 16) | (x >> 15)\n";
/// `u32::MAX` OR'd with a non-constant zero-mask term folds to `Const(MAX)`
/// in `backend_terms` before the disjoint arm; the backend must keep `ORX`
/// rather than splitting into `Xor(MAX, b)`.
const MAX_OR_ZERO: &str = "x y d e f\nprocedure main\n  d ^= 4294967295 | ((x >> 31) & 2);\n  e ^= ((x >> 31) & 2) | 4294967295;\n  f ^= (y | 4294967295) | ((x >> 31) & 2)\n";

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

fn checked(m: &Module) -> Checked<'_> {
    wf::check(m).expect("well formed")
}

/// `src` compiled.
fn compiled(src: &str) -> Compiled {
    compile(&checked(&module(src))).expect("compiles")
}

fn atom(v: Value) -> Option<T> {
    Some(T::Atom(v.0))
}

fn val(i: u32) -> Box<Expr> {
    Box::new(Expr::Val(Value(i)))
}

fn shift(op: ShiftOp, a: Box<Expr>, k: u32) -> Box<Expr> {
    Box::new(Expr::Shift(op, a, k))
}

fn bin(op: BinOp, a: Box<Expr>, b: Box<Expr>) -> Box<Expr> {
    Box::new(Expr::Bin(op, a, b))
}

fn is_or(t: &T) -> bool {
    matches!(t, T::Bin(c, ..) if *c == op_code(BinOp::Or))
}

#[test]
fn disjoint_or_programs_pass_the_structural_check() {
    for (label, src) in [
        ("rotate", ROTATE),
        ("bswap", BSWAP),
        ("a1", A1),
        ("a2", A2),
        ("overlap", OVERLAP),
        ("max_or_zero", MAX_OR_ZERO),
    ] {
        let m = module(src);
        let c = checked(&m);
        let p = compile(&c).unwrap_or_else(|e| panic!("{label}: {e}"));
        backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{label}: {e}"));
    }
}

#[test]
fn backend_terms_write_a_disjoint_or_as_xor_and_keep_an_overlapping_one() {
    let (l, r) = (ShiftOp::Left, ShiftOp::Right);
    let rot = bin(BinOp::Or, shift(l, val(0), 25), shift(r, val(0), 7));
    assert!(matches!(expr(&rot, &atom), Some(T::Xor(0, ref v)) if v.len() == 2));
    // A1: `!!(1 - (y >> 31))` is the sum itself; its mask is 1
    let sum = bin(BinOp::Sub, Box::new(Expr::Lit(1)), shift(r, val(1), 31));
    let nn = Box::new(Expr::Not(Box::new(Expr::Not(sum))));
    let a1 = bin(BinOp::Or, nn, shift(l, val(0), 1));
    let t = expr(&a1, &atom).expect("a term");
    assert!(matches!(&t, T::Xor(0, v) if matches!(v[..], [T::Sum(..), _] | [_, T::Sum(..)])));
    // A2: a 0/1 factor keeps the other's mask; `u32::MAX * b` is a sum
    let bool_mul = bin(BinOp::Mul, shift(r, val(1), 31), shift(l, val(0), 4));
    let a2 = bin(
        BinOp::Or,
        bool_mul,
        bin(BinOp::And, val(2), Box::new(Expr::Lit(15))),
    );
    assert!(matches!(expr(&a2, &atom), Some(T::Xor(..))));
    let neg = bin(
        BinOp::Mul,
        Box::new(Expr::Lit(u32::MAX)),
        shift(r, val(1), 31),
    );
    let kept = bin(BinOp::Or, neg, shift(l, val(0), 1));
    assert!(is_or(&expr(&kept, &atom).expect("a term")));
    let zero = bin(
        BinOp::Mul,
        bin(BinOp::And, val(0), Box::new(Expr::Lit(0))),
        val(1),
    );
    let gone = bin(BinOp::Or, zero, val(2));
    assert_eq!(expr(&gone, &atom), Some(T::Atom(2)));
    // the near miss: bit 16 can be 1 in both
    let over = bin(BinOp::Or, shift(l, val(0), 16), shift(r, val(0), 15));
    assert!(is_or(&expr(&over, &atom).expect("a term")));
}

#[test]
fn a_forged_split_of_an_overlapping_or_is_refused() {
    let m = module(OVERLAP);
    let forged = compiled(&OVERLAP.replace('|', "^"));
    assert!(forged.asm.contains("SLLX") && forged.asm.contains("SRLX"));
    let e = backend_struct::check(&checked(&m), &forged).expect_err("a forged split");
    assert!(!e.is_empty());
    // the same swap on a disjoint `|` is the program's own code
    let rot = compiled(&ROTATE.replace('|', "^"));
    backend_struct::check(&checked(&module(ROTATE)), &rot).expect("the split itself");
}

pub(crate) fn struct_ok(label: &str, l: &recant_lift::Lifted) -> Compiled {
    if let Some(w) = &l.memory {
        let c = wf::check(&w.module).expect("wrapped checked");
        let p = compile_mem(&c, w.msize()).unwrap_or_else(|e| panic!("{label}: {e}"));
        backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{label}: {e}"));
        p
    } else {
        let c = l.checked().expect("checked");
        let p = compile(&c).unwrap_or_else(|e| panic!("{label}: {e}"));
        backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{label}: {e}"));
        p
    }
}

/// FIPS 180-4's `"abc"` block, as big-endian words.
pub(crate) fn abc_words() -> [u32; 16] {
    let mut block = [0u8; 64];
    block[..3].copy_from_slice(b"abc");
    block[3] = 0x80;
    block[63] = 24;
    core::array::from_fn(|i| u32::from_be_bytes(block[4 * i..][..4].try_into().expect("4")))
}

pub(crate) fn run_both(p: &Compiled, start: &[u32], end: &[u32], label: &str) {
    for (from, to, dir) in [
        (start, end, EmuDir::Forward),
        (end, start, EmuDir::Backward),
    ] {
        match p.run(p.load(from, dir), 1_000_000) {
            EmuOutcome::Done(m) => assert_eq!(m, to, "{label} PISA-T {dir:?}"),
            o => panic!("{label} PISA-T {dir:?}: {o:?}"),
        }
    }
}

#[test]
fn real_kernels_pass_the_structural_check_and_run_like_native() {
    let (_, l) = crate::sha256_rv32::both(crate::sha256_rv32::rv32_ir());
    struct_ok("sha256::compress", &l);
    let ir = crate::beachhead_12::ir_rv32(0);
    let w = abc_words();
    // schedule_step: W[16] and W[17] of "abc"
    let (_, _, l) = crate::beachhead_12::both(ir, "sha256", "schedule_step");
    let p = struct_ok("sha256::schedule_step", &l);
    for t in 16..18 {
        let args = [w[t - 16], w[t - 15], w[t - 7], w[t - 2]];
        let want = native::schedule_step(args[0], args[1], args[2], args[3]);
        let start = l.store(&args);
        let mut end = start.clone();
        end[l.outputs[0]] = want;
        run_both(&p, &start, &end, "schedule_step");
    }
    // round: rounds 0..4 of "abc" from H(0), K[t] + W[t]
    let (_, _, l) = crate::beachhead_12::both(ir, "sha256", "round");
    let p = struct_ok("sha256::round", &l);
    let k = [0x428a_2f98u32, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5];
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
    for t in 0..4 {
        let kw = k[t].wrapping_add(w[t]);
        let mut start = wr.store(&l, &[kw]);
        let mut mem = vec![0u32; wr.msize() as usize];
        mem[base..base + 8].copy_from_slice(&state);
        start.extend_from_slice(&mem);
        native::round(&mut state, kw);
        if t == 0 {
            // FIPS 180-4, Appendix B.1: a and e after round 0
            assert_eq!((state[0], state[4]), (0x5d6a_ebcd, 0xfa2a_4622));
        }
        let end = recant_mir::interp::run(&c, Dir::Forward, 64, 64, &start).expect("runs");
        assert_eq!(end[vars + base..vars + base + 8], state, "round {t}");
        run_both(&p, &start, &end, "round");
    }
}

/// The claim over the 32-bit words `vars` (a counterexample's inputs).
pub(crate) fn lemma(name: &str, vars: &[&str], claim: &str) -> Certificate {
    let decls = bv(vars);
    Certificate {
        claim: Claim::Rule,
        name: name.into(),
        query: format!("{decls}(check-sat)\n(reset)\n{decls}(assert (not {claim}))\n(check-sat)\n"),
        inputs: vars.iter().map(|v| (*v).into()).collect(),
        lemmas: Vec::new(),
        refine: None,
    }
}

fn bv(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("(declare-const {n} (_ BitVec 32))\n"))
        .collect()
}

/// `(x & !m) == 0`: no bit of `x` outside `m`.
fn within(x: &str, m: &str) -> String {
    format!("(= (bvand {x} (bvnot {m})) #x00000000)")
}

fn hex(k: u32) -> String {
    format!("#x{k:08x}")
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn disjoint_or_transfer_functions_prove_and_the_near_miss_is_refuted() {
    let z3 = z3();
    let premise = within("x", "m");
    let both = format!("(and {} {})", within("x", "mx"), within("y", "my"));
    let mut proved = vec![
        lemma(
            "shl",
            &["x", "m", "k"],
            &format!("(=> {premise} {})", within("(bvshl x k)", "(bvshl m k)")),
        ),
        lemma(
            "lshr",
            &["x", "m", "k"],
            &format!("(=> {premise} {})", within("(bvlshr x k)", "(bvlshr m k)")),
        ),
        lemma(
            "and",
            &["x", "y", "mx", "my"],
            &format!("(=> {both} {})", within("(bvand x y)", "(bvand mx my)")),
        ),
        lemma(
            "or",
            &["x", "y", "mx", "my"],
            &format!("(=> {both} {})", within("(bvor x y)", "(bvor mx my)")),
        ),
        lemma(
            "xor",
            &["x", "y", "mx", "my"],
            &format!("(=> {both} {})", within("(bvxor x y)", "(bvor mx my)")),
        ),
        lemma(
            "mul 1",
            &["x", "y", "my"],
            &format!(
                "(=> (and {} {}) {})",
                within("x", "#x00000001"),
                within("y", "my"),
                within("(bvmul x y)", "my")
            ),
        ),
        lemma(
            "mul 1 right",
            &["x", "y", "mx"],
            &format!(
                "(=> (and {} {}) {})",
                within("x", "mx"),
                within("y", "#x00000001"),
                within("(bvmul x y)", "mx")
            ),
        ),
        lemma(
            "mul 0",
            &["x", "y"],
            &format!(
                "(=> {} (= (bvmul x y) #x00000000))",
                within("x", "#x00000000")
            ),
        ),
        lemma(
            "mul 0 right",
            &["x", "y"],
            &format!(
                "(=> {} (= (bvmul x y) #x00000000))",
                within("y", "#x00000000")
            ),
        ),
        lemma(
            "not and lt",
            &["x", "y"],
            &format!(
                "(and {} {})",
                within("(ite (= x #x00000000) #x00000001 #x00000000)", "#x00000001"),
                within("(ite (bvult x y) #x00000001 #x00000000)", "#x00000001")
            ),
        ),
        lemma(
            "disjoint or is xor",
            &["a", "b", "ma", "mb"],
            &format!(
                "(=> (and {} {} (= (bvand ma mb) #x00000000)) (= (bvor a b) (bvxor a b)))",
                within("a", "ma"),
                within("b", "mb")
            ),
        ),
    ];
    // rotations by every constant amount (`T::Rot` has no `to_expr`)
    let rot = |dir: &str| {
        let parts: String = (0..32)
            .map(|k| {
                format!(
                    " {}",
                    within(&format!("((_ {dir} {k}) x)"), &format!("((_ {dir} {k}) m)"))
                )
            })
            .collect();
        lemma(dir, &["x", "m"], &format!("(=> {premise} (and{parts}))"))
    };
    proved.push(rot("rotate_left"));
    proved.push(rot("rotate_right"));
    // `bit_mask(hi)` for every `hi: u32`, partitioned by `hi.leading_zeros()`
    // into all 33 disjoint ranges: `hi == 0` (k = 32, mask 0) and
    // `hi in [2^(31 - k), u32::MAX >> k]` (k in 0..32, mask `u32::MAX >> k`).
    let mut masks = format!(
        " (=> (and (= hi #x00000000) (bvule x hi)) {})",
        within("x", "#x00000000")
    );
    for k in 0..32u32 {
        let lo = 1u32 << (31 - k);
        let m = u32::MAX >> k;
        masks.push_str(&format!(
            " (=> (and (bvule {} hi) (bvule hi {}) (bvule x hi)) {})",
            hex(lo),
            hex(m),
            within("x", &hex(m))
        ));
    }
    proved.push(lemma(
        "bit_mask of term_max",
        &["x", "hi"],
        &format!("(and{masks})"),
    ));
    for c in &proved {
        assert_eq!(
            prove(&z3, c).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            c.name
        );
    }
    let near = lemma(
        "overlapping shifts",
        &["x"],
        "(= (bvor (bvshl x #x00000010) (bvlshr x #x0000000f)) (bvxor (bvshl x #x00000010) (bvlshr x #x0000000f)))",
    );
    assert!(matches!(
        prove(&z3, &near).expect("z3").outcome,
        Outcome::Refuted(_)
    ));
    for (label, src) in [("rotate", ROTATE), ("bswap", BSWAP), ("a1", A1), ("a2", A2)] {
        let m = module(src);
        let c = checked(&m);
        let p = compile(&c).expect("compiles");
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
