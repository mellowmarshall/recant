//! Variable-shift `cswap` barrel-shifter collapse and non-commutative
//! `backend_terms::bin` checks (#2306).

use crate::support::{prove, z3};
use recant_ast::contracts::declared_words;
use recant_backend::{Compiled, compile, compile_mem};
use recant_mir::ir::{BinOp, Expr, Module, Value};
use recant_mir::lower::{lower, lower_contracted};
use recant_mir::wf::{self, Checked};
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::backend_rules::words;
use recant_smt::backend_struct;
use recant_smt::backend_terms::{T, bin, to_expr};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::sim_backend;
use std::path::Path;

const VAR_SHIFTS: &str =
    "a b d e f\nprocedure main\n  d ^= a << b;\n  e ^= a >> b;\n  f ^= a >>$ b\n";
const CONST_BASES: &str = "b d0 d1 d2 d3 d4 d5 d6 d7\nprocedure main\n  d0 ^= 0 << b;\n  d1 ^= 1 << b;\n  d2 ^= 2147483648 << b;\n  d3 ^= 4294967295 >> b;\n  d4 ^= 0 >> b;\n  d5 ^= 0 >>$ b;\n  d6 ^= 2147483648 >>$ b;\n  d7 ^= 4294967295 >>$ b\n";
const EXPR_COUNTS: &str = "a k y d1 d2\nprocedure main\n  d1 ^= ((1 << ((a & 3) << 3)) - 1) & y;\n  d2 ^= (a & 1) << (2 * k + 1)\n";
const NESTED_SHIFTS: &str = "a b c d\nprocedure main\n  d ^= (a << b) << c\n";
const MEM_SHIFT: &str = "a d\nprocedure main\n  d ^= m[(1 << (a & 3)) - 1]\n";
const COND_SHIFT: &str =
    "a b d\nprocedure main\n  if (a << b) == 0 then d += 1 else d += 2 fi d == 1\n";
const NON_BARREL_WIDE: &str = "x y d\nprocedure main\n  d ^= (!!(x >> 5)) * y\n";

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

fn checked(m: &Module) -> Checked<'_> {
    wf::check(m).expect("well formed")
}

fn check_example(rel: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    let src = std::fs::read_to_string(&path).expect("reads example");
    let parsed = recant_syntax::contracts::parse_file(&path, &src).expect("parses example");
    let (m, _) = lower_contracted(&parsed).expect("lowers example");
    let msize = declared_words(&parsed.arrays).unwrap_or(0);
    let c = checked(&m);
    let p = compile_mem(&c, msize).expect("compiles example");
    backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{rel}: {e}"));
}

fn spilled_shift_src() -> String {
    let mut vars: Vec<String> = (0..32).map(|i| format!("v{i}")).collect();
    vars.extend(
        ["s0", "s1", "s2", "s3", "d"]
            .into_iter()
            .map(str::to_string),
    );
    let mut stmts = Vec::new();
    for i in 0..32 {
        stmts.push(format!("  v{i} += s{}", i % 4));
    }
    stmts.extend([
        "  d ^= s0 << s1".to_string(),
        "  d ^= s2 >> s3".to_string(),
        "  d ^= s0 >>$ s3".to_string(),
    ]);
    for i in 0..32 {
        stmts.push(format!("  v{i} ^= s{}", (i + 1) % 4));
    }
    format!("{}\nprocedure main\n{}", vars.join(" "), stmts.join(";\n"))
}

fn patch_inst(p: &Compiled, at: usize, new_k: u32) -> Compiled {
    let mut q = p.clone();
    let step = &mut q.steps[0];
    let mut offset = 0usize;
    for inst in &step.insts[..at] {
        offset += words(inst).expect("words").len();
    }
    let old_len = words(&step.insts[at]).expect("old words").len();
    let mut patched = step.insts[at].clone();
    patched.k = new_k;
    let new_words = words(&patched).expect("new words");
    assert_eq!(old_len, new_words.len(), "same word length");
    let label = step.target.step(step.block, step.at);
    let start = q.program.labels[&label] as usize + offset;
    q.program.machine.prog[start..start + old_len].copy_from_slice(&new_words);
    step.insts[at] = patched;
    q
}

fn bv_cert(name: &str, body: &str) -> Certificate {
    Certificate {
        claim: Claim::BackendRule,
        name: name.to_string(),
        query: format!(
            "(set-logic QF_BV)\n(declare-const a (_ BitVec 32))\n(declare-const count (_ BitVec 32))\n(declare-const t (_ BitVec 32))\n(declare-const e (_ BitVec 32))\n(declare-const c (_ BitVec 32))\n(declare-const t1 (_ BitVec 32))\n(declare-const e2 (_ BitVec 32))\n(check-sat)\n(assert (not {body}))\n(check-sat)\n"
        ),
        inputs: vec!["a".into(), "count".into()],
        lemmas: Vec::new(),
        refine: None,
    }
}

fn smt_stage(op: &str, prev: &str, count: &str, i: u32) -> String {
    let n = 1u32 << i;
    let bit = format!("(bvlshr (bvshl {count} (_ bv{} 32)) (_ bv31 32))", 31 - i);
    let cand = match op {
        "shl" => format!("(bvshl {prev} (_ bv{n} 32))"),
        "shr" => format!("(bvlshr {prev} (_ bv{n} 32))"),
        "sar" => {
            let mask = u32::MAX << (32 - n);
            format!(
                "(bvadd (bvlshr {prev} (_ bv{n} 32)) (bvmul (bvlshr {prev} (_ bv31 32)) (_ bv{mask} 32)))"
            )
        }
        _ => unreachable!(),
    };
    format!("(ite (not (= {bit} (_ bv0 32))) {cand} {prev})")
}

fn smt_barrel(op: &str, a: &str, count: &str, with_wide: bool) -> String {
    let mut cur = a.to_string();
    for i in 0..5 {
        cur = smt_stage(op, &cur, count, i);
    }
    if !with_wide {
        return cur;
    }
    let fill = match op {
        "sar" => format!("(bvneg (bvlshr {a} (_ bv31 32)))"),
        _ => "(_ bv0 32)".to_string(),
    };
    format!("(ite (not (= (bvlshr {count} (_ bv5 32)) (_ bv0 32))) {fill} {cur})")
}

#[test]
fn backend_terms_bin_preserves_non_commutative_operand_order() {
    let x = T::Atom(0);
    let y = T::Atom(1);
    for op in [
        BinOp::Shl,
        BinOp::Shr,
        BinOp::Sar,
        BinOp::Div,
        BinOp::Rem,
        BinOp::SDiv,
        BinOp::SRem,
    ] {
        let xy = bin(op, &x, &y);
        let yx = bin(op, &y, &x);
        assert_ne!(xy, yx, "{op:?}");
        if matches!(op, BinOp::Shl | BinOp::Shr | BinOp::Sar) {
            assert_eq!(
                to_expr(&xy),
                Some(Expr::Bin(
                    op,
                    Box::new(Expr::Val(Value(0))),
                    Box::new(Expr::Val(Value(1)))
                )),
                "{op:?}"
            );
            assert_eq!(
                to_expr(&yx),
                Some(Expr::Bin(
                    op,
                    Box::new(Expr::Val(Value(1))),
                    Box::new(Expr::Val(Value(0)))
                )),
                "{op:?}"
            );
        }
    }
}

#[test]
fn backend_struct_refuses_swapped_shift_operands() {
    for sym in ["<<", ">>", ">>$"] {
        let want_src = format!("x y d\nprocedure main\n  d ^= x {sym} y\n");
        let swap_src = format!("x y d\nprocedure main\n  d ^= y {sym} x\n");
        let wm = module(&want_src);
        let wc = checked(&wm);
        let wp = compile(&wc).expect("compiles want");
        let sm = module(&swap_src);
        let sc = checked(&sm);
        let sp = compile(&sc).expect("compiles swap");
        let err = backend_struct::check_steps(&wc, &sp, &sp.steps)
            .expect_err(&format!("swapped {sym} must be refused"));
        assert!(
            err.contains("do not compose") || err.contains("not the instance's"),
            "{sym}: {err}"
        );
        backend_struct::check(&wc, &wp).expect("original passes");
    }
}

#[test]
fn variable_shifts_and_real_examples_pass_backend_struct() {
    for (label, src, msize) in [
        ("var_shifts", VAR_SHIFTS, 0),
        ("const_bases", CONST_BASES, 0),
        ("expr_counts", EXPR_COUNTS, 0),
        ("nested_shifts", NESTED_SHIFTS, 0),
        ("mem_shift", MEM_SHIFT, 16),
        ("cond_shift", COND_SHIFT, 0),
        ("non_barrel_wide", NON_BARREL_WIDE, 0),
    ] {
        let m = module(src);
        let c = checked(&m);
        let p = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{label}: {e}"));
        backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{label}: {e}"));
    }
    let spilled = spilled_shift_src();
    let m = module(&spilled);
    let c = checked(&m);
    let p = compile(&c).expect("spilled compiles");
    backend_struct::check(&c, &p).expect("spilled variable shifts pass");
    check_example("spec/lang/examples/scoped/aead.rc");
    check_example("spec/lang/examples/scoped/poly1305.rc");
}

#[test]
fn tampered_barrel_shifter_steps_are_refused() {
    let shl_m = module("a b d\nprocedure main\n  d ^= a << b\n");
    let shl_c = checked(&shl_m);
    let shl_p = compile(&shl_c).expect("shl compiles");
    let insts = &shl_p.steps[0].insts;

    let stage16 = insts
        .iter()
        .position(|i| i.rule == "sllx" && i.k == 16)
        .expect("stage 16 sllx");
    assert!(
        backend_struct::check(&shl_c, &patch_inst(&shl_p, stage16, 8)).is_err(),
        "wrong stage shift n must fail"
    );

    let wide_srl = insts
        .iter()
        .position(|i| i.rule == "srlx" && i.k == 5)
        .expect("wide srlx");
    assert!(
        backend_struct::check(&shl_c, &patch_inst(&shl_p, wide_srl, 6)).is_err(),
        "wrong wide shift must fail"
    );

    let bit_sll = insts
        .iter()
        .position(|i| i.rule == "sllx" && i.k == 28)
        .expect("bit_3 sllx");
    assert!(
        backend_struct::check(&shl_c, &patch_inst(&shl_p, bit_sll, 29)).is_err(),
        "wrong bit_i extraction must fail"
    );

    let sar_m = module("a b d\nprocedure main\n  d ^= a >>$ b\n");
    let sar_c = checked(&sar_m);
    let sar_p = compile(&sar_c).expect("sar compiles");
    let fill_inst = sar_p.steps[0]
        .insts
        .iter()
        .position(|i| i.rule == "xorhi" && i.k == 0xFFFF)
        .expect("sar stage-16 fill mask");
    assert!(
        backend_struct::check(&sar_c, &patch_inst(&sar_p, fill_inst, 0xFF00)).is_err(),
        "wrong Sar fill mask must fail"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn barrel_shifter_laws_prove_and_near_misses_refute_in_z3() {
    let solver = z3();
    for i in 0..5u32 {
        let q = bv_cert(
            &format!("barrel bit_{i}"),
            &format!(
                "(= (bvlshr (bvshl count (_ bv{} 32)) (_ bv31 32)) (bvand (bvlshr count (_ bv{i} 32)) (_ bv1 32)))",
                31 - i
            ),
        );
        assert_eq!(
            prove(&solver, &q).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            q.name
        );
    }
    let wide_q = bv_cert(
        "barrel wide",
        "(= (not (= (bvlshr count (_ bv5 32)) (_ bv0 32))) (bvuge count (_ bv32 32)))",
    );
    assert_eq!(
        prove(&solver, &wide_q).expect("z3").outcome,
        Outcome::Proved
    );

    for (op, smt_op) in [("shl", "bvshl"), ("shr", "bvlshr"), ("sar", "bvashr")] {
        let q = bv_cert(
            &format!("barrel {op}"),
            &format!(
                "(= {} ({smt_op} a count))",
                smt_barrel(op, "a", "count", true)
            ),
        );
        assert_eq!(
            prove(&solver, &q).expect("z3").outcome,
            Outcome::Proved,
            "{op}"
        );
    }
    for i in 0..5u32 {
        let n = 1u32 << i;
        let mask = u32::MAX << (32 - n);
        let q = bv_cert(
            &format!("sar_step {n}"),
            &format!(
                "(= (bvadd (bvlshr a (_ bv{n} 32)) (bvmul (bvlshr a (_ bv31 32)) (_ bv{mask} 32))) (bvashr a (_ bv{n} 32)))"
            ),
        );
        assert_eq!(
            prove(&solver, &q).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            q.name
        );
    }

    let flag = "(ite (= c (_ bv0 32)) (_ bv0 32) (_ bv1 32))";
    let mux =
        |cond: &str, th: &str, el: &str| format!("(ite (not (= {cond} (_ bv0 32))) {th} {el})");
    for (name, body) in [
        ("mux zero", format!("(= {} e)", mux("(_ bv0 32)", "t", "e"))),
        ("mux nonzero", format!("(= {} t)", mux("(_ bv7 32)", "t", "e"))),
        ("mux same", format!("(= {} t)", mux("c", "t", "t"))),
        (
            "mux nest then",
            format!("(= {} {})", mux("c", &mux("c", "t1", "e"), "e2"), mux("c", "t1", "e2")),
        ),
        (
            "mux nest else",
            format!("(= {} {})", mux("c", "t", &mux("c", "t1", "e2")), mux("c", "t", "e2")),
        ),
        (
            "mux expand",
            format!("(= {} (bvxor e (bvmul {flag} (bvxor e t))))", mux("c", "t", "e")),
        ),
        ("shl zero", "(= (bvshl (_ bv0 32) count) (_ bv0 32))".to_string()),
        ("shr zero", "(= (bvlshr (_ bv0 32) count) (_ bv0 32))".to_string()),
        ("sar zero", "(= (bvashr (_ bv0 32) count) (_ bv0 32))".to_string()),
        ("sar max", "(= (bvashr (_ bv4294967295 32) count) (_ bv4294967295 32))".to_string()),
        (
            "mux bounds",
            "(=> (and (bvule (_ bv2 32) t) (bvule t (_ bv10 32)) (bvule (_ bv4 32) e) (bvule e (_ bv12 32)) (= (bvand t (bvnot (_ bv15 32))) (_ bv0 32)) (= (bvand e (bvnot (_ bv15 32))) (_ bv0 32))) (and (bvule (_ bv2 32) (ite (not (= c (_ bv0 32))) t e)) (bvule (ite (not (= c (_ bv0 32))) t e) (_ bv12 32)) (= (bvand (ite (not (= c (_ bv0 32))) t e) (bvnot (_ bv15 32))) (_ bv0 32))))".to_string(),
        ),
    ] {
        let q = bv_cert(name, &body);
        assert_eq!(prove(&solver, &q).expect("z3").outcome, Outcome::Proved, "{name}");
    }

    for (name, body) in [
        (
            "dropped wide guard",
            format!("(= {} (bvshl a count))", smt_barrel("shl", "a", "count", false)),
        ),
        (
            "wrong bit_3 index",
            "(= (bvlshr (bvshl count (_ bv29 32)) (_ bv31 32)) (bvand (bvlshr count (_ bv3 32)) (_ bv1 32)))".to_string(),
        ),
        (
            "shr for sar",
            format!("(= {} (bvashr a count))", smt_barrel("shr", "a", "count", true)),
        ),
    ] {
        let q = bv_cert(name, &body);
        assert!(
            matches!(prove(&solver, &q).expect("z3").outcome, Outcome::Refuted(_)),
            "{name} must refute"
        );
    }

    let m = module(VAR_SHIFTS);
    let c = checked(&m);
    let p = compile(&c).expect("compiles");
    for cert in [
        backend(&c, &p, "var_shifts").expect("backend"),
        backend_back(&p, "var_shifts back").expect("backend_back"),
        sim_backend::backend(&c, &p, "var_shifts sim").expect("sim_backend"),
        sim_backend::backend_back(&c, &p, "var_shifts sim back").expect("sim_backend_back"),
    ] {
        assert_eq!(
            prove(&solver, &cert).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            cert.name
        );
    }
}
