//! Padded constant global table layout, masked loads, and exact-len OOB
//! refutation on the trusted side (#695).

use crate::support::{prove, z3};
use recant_ast::ast::{Expr, ExprKind, Stmt, StmtKind};
use recant_backend::compile_mem;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Kind};
use recant_smt::llvm_mem::Array;
use recant_smt::model::Val;
use recant_smt::{lift_load, lift_mem, lift_struct, sim_backend, sim_lift};

const LAYOUT64: &str = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"";
const LAYOUT32: &str = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"";
const PANIC32: &str = "declare dso_local void @panic() unnamed_addr #0\nattributes #0 = { cold noinline noreturn nounwind \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\n";
const G3: &str = "@G = private unnamed_addr constant [12 x i8] c\"\\11\\11\\11\\11\\02\\02\\02\\02\\03\\03\\03\\03\", align 4\n";
const G5: &str = "@G5 = private unnamed_addr constant [20 x i8] c\"\\01\\00\\00\\00\\02\\00\\00\\00\\03\\00\\00\\00\\04\\00\\00\\00\\05\\00\\00\\00\", align 4\n";

fn both(ir: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, "f").unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, "f").unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

fn mask_ir(mask: u32, non_fwd: bool) -> String {
    let tail = if non_fwd {
        "  %y = xor i32 %x, 5\n  ret i32 %y"
    } else {
        "  ret i32 %x"
    };
    format!(
        "{LAYOUT64}\n{G3}define noundef i32 @f(i32 noundef %i) {{\nstart:\n  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  %x = load i32, ptr %p, align 4\n{tail}\n}}\n"
    )
}

fn guard_rv32_ir(limit: u32) -> String {
    format!(
        "{LAYOUT32}\n{G3}define dso_local noundef i32 @f(i32 noundef %i) unnamed_addr {{\nstart:\n  %ok = icmp ult i32 %i, {limit}\n  br i1 %ok, label %go, label %trap\ntrap:\n  tail call void @panic() #0\n  unreachable\ngo:\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i32 %i\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n{PANIC32}"
    )
}

fn multi_ir() -> String {
    format!(
        "{LAYOUT64}\n{G3}{G5}define noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(12) %t, i32 noundef %i) {{\nstart:\n  %t0 = load i32, ptr %t, align 4\n  %m1 = and i32 %i, 2\n  %k1 = zext nneg i32 %m1 to i64\n  %p1 = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k1\n  %v1 = load i32, ptr %p1, align 4\n  %m2 = and i32 %i, 4\n  %k2 = zext nneg i32 %m2 to i64\n  %p2 = getelementptr inbounds nuw [4 x i8], ptr @G5, i64 %k2\n  %v2 = load i32, ptr %p2, align 4\n  %a = xor i32 %t0, %v1\n  %r = xor i32 %a, %v2\n  ret i32 %r\n}}\n"
    )
}

fn shadow_ir() -> String {
    format!(
        "{LAYOUT64}\n{G3}define void @f(ptr noalias noundef align 4 dereferenceable(16) %dst, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 2\n  %k = zext nneg i32 %m to i64\n  %pg = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  %v = load i32, ptr %pg, align 4\n  %j = and i32 %i, 3\n  %kj = zext nneg i32 %j to i64\n  %pd = getelementptr inbounds nuw [4 x i8], ptr %dst, i64 %kj\n  store i32 %v, ptr %pd, align 4\n  ret void\n}}\n"
    )
}

fn relit(e: &mut Expr, from: u32, to: u32) {
    match &mut e.kind {
        ExprKind::Lit(v) if *v == from => *v = to,
        ExprKind::Bin(_, a, b) => {
            relit(a, from, to);
            relit(b, from, to);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => relit(a, from, to),
        _ => {}
    }
}

fn rewrite_lifted(l: &Lifted, updates: bool, if_conds: bool, change: impl Fn(&mut Expr)) -> Lifted {
    let mut l = l.clone();
    fn stmts(body: &mut [Stmt], updates: bool, if_conds: bool, change: &dyn Fn(&mut Expr)) {
        for s in body {
            match &mut s.kind {
                StmtKind::Mem { e, .. } if !if_conds && !matches!(e.kind, ExprKind::Lit(_)) => {
                    change(e);
                }
                StmtKind::Update { e, .. } if updates => change(e),
                StmtKind::If { c, t, f, d } => {
                    if if_conds {
                        change(c);
                        change(d);
                    }
                    stmts(t, updates, if_conds, change);
                    stmts(f, updates, if_conds, change);
                }
                _ => {}
            }
        }
    }
    for proc in l.program.procs.iter_mut().filter(|p| p.name.text == "main") {
        stmts(&mut proc.body, updates, if_conds, &change);
    }
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    if let Some(w) = l.memory.as_mut() {
        for proc in w.program.procs.iter_mut().filter(|p| p.name.text == "main") {
            stmts(&mut proc.body, updates, if_conds, &change);
        }
        w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    }
    l
}

fn assert_refuted_at(
    s: &recant_smt::solver::Z3,
    cert: &Certificate,
    expected_idx: u128,
    why: &str,
) {
    let v = prove(s, cert).unwrap_or_else(|e| panic!("{why}: {e}"));
    let Outcome::Refuted(cex) = v.outcome else {
        panic!(
            "{why}: expected Refuted at {expected_idx}, got {:?}",
            v.outcome
        );
    };
    assert!(
        cex.iter().any(|(_, val)| *val == Val::Bv(expected_idx)),
        "{why}: expected counterexample index {expected_idx}, got {:?}",
        &*cex
    );
}

fn all_certs(f: &Func, l: &Lifted, name: &str) -> Vec<Certificate> {
    let c_lift = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("wrapped");
    let c_mem = wf::check(&w.module).expect("wrapped checked");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    assert!(p.stubs().is_empty(), "{name}: expected zero guard stubs");
    vec![
        cert_lift::lift(f, &c_lift, &Io::of(l), name).expect("lift"),
        lift_mem::wrapper(f, l, name).expect("lift-mem"),
        lift_struct::certificate(f, l, name).expect("lift-struct"),
        sim_lift::lift(f, l, name).expect("lift-sim"),
        backend_cert::backend(&c_mem, &p, name).expect("backend"),
        sim_backend::backend(&c_mem, &p, name).expect("backend-sim"),
        backend_cert::backend_back(&p, name).expect("backend-back"),
        sim_backend::backend_back(&c_mem, &p, &format!("{name} back")).expect("backend-back-sim"),
    ]
}

/// #695 Tier 1: `llvm_mem::Array::slot_len` matches `recant-lift` in lockstep,
/// `Kind::Load.len` stays exact (3, not 4), layout spacing and shadow placement
/// match, tampered overflow returns an error without panicking, and mutated
/// masks are refused structurally.
#[test]
fn padded_const_table_layout_and_exact_len_match_lifter() {
    let arr = |bytes: u32, width: u32, is_const: bool| Array {
        name: if is_const { "@G" } else { "p" }.into(),
        bytes,
        width,
        base: 0,
        init: is_const.then(|| vec![0; (bytes / (width / 8)).min(4) as usize]),
        shadow: None,
        history: None,
        slice: false,
    };
    assert_eq!(arr(0, 32, true).slot_len(), Some(0));
    assert_eq!(arr(4, 32, true).slot_len(), Some(1));
    assert_eq!(arr(8, 32, true).slot_len(), Some(2));
    assert_eq!(arr(12, 32, true).slot_len(), Some(4));
    assert_eq!(arr(16, 32, true).slot_len(), Some(4));
    assert_eq!(arr(20, 32, true).slot_len(), Some(8));
    assert_eq!(arr(2050, 16, true).slot_len(), Some(2048));
    assert_eq!(arr(16_384, 8, true).slot_len(), Some(16_384));
    // Tables above MAX_PAD_SLOTS (16,384) stay unpadded so they never cross MAX_BASE (32,767).
    assert_eq!(arr(16_385, 8, true).slot_len(), Some(16_385));
    assert_eq!(arr(12, 32, false).slot_len(), Some(3));
    assert_eq!(arr(2050, 16, false).slot_len(), Some(1025));
    // #773: a read-only slice pads up to MAX_SLICE_PAD_SLOTS (4,096).
    let sl = |words: u32| Array {
        name: "s".into(),
        bytes: words * 4,
        width: 32,
        base: 0,
        init: None,
        shadow: None,
        history: None,
        slice: true,
    };
    assert_eq!(Array::MAX_SLICE_PAD_SLOTS, 4_096);
    for (cap, slots) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 4),
        (9, 16),
        (43, 64),
        (4_096, 4_096),
        (4_097, 4_097),
        (8_192, 8_192),
    ] {
        assert_eq!(sl(cap).slot_len(), Some(slots), "slice cap {cap}");
        assert_eq!(sl(cap).len(), cap, "slice len stays exact at {cap}");
    }

    // RV32IM guarded 3-entry table: exact Kind::Load.len == 3, msize == 4.
    let (fg, lg) = both(&guard_rv32_ir(3));
    let fm = fg.memory.as_ref().expect("mem");
    assert_eq!(fm.msize, 4);
    assert_eq!(
        (
            fm.arrays[0].bytes,
            fm.arrays[0].len(),
            fm.arrays[0].slot_len()
        ),
        (12, 3, Some(4))
    );
    let load_len = fg
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find_map(|i| match i.kind {
            Kind::Load { base, len, .. } => Some((base, len)),
            _ => None,
        });
    assert_eq!(load_len, Some((0, 3)));
    lift_struct::check(&fg, &lg).expect("structural check passes");
    lift_mem::wrapper(&fg, &lg, "g3").expect("lift-mem builds");

    // Multi-array layout: param(3) + @G(3->4) + @G5(5->8) => msize 15.
    let (fmul, lmul) = both(&multi_ir());
    let mm = fmul.memory.as_ref().expect("mem");
    assert_eq!(mm.msize, 15);
    assert_eq!(
        mm.arrays
            .iter()
            .map(|a| (a.base, a.len(), a.slot_len()))
            .collect::<Vec<_>>(),
        vec![(0, 3, Some(3)), (3, 3, Some(4)), (7, 5, Some(8))]
    );
    lift_struct::check(&fmul, &lmul).expect("multi structural check passes");
    lift_mem::wrapper(&fmul, &lmul, "multi").expect("multi lift-mem builds");

    // Written array + padded constant global: shadow at 8, msize 12.
    let (fsh, lsh) = both(&shadow_ir());
    let ms = fsh.memory.as_ref().expect("mem");
    assert_eq!(
        (ms.msize, ms.arrays[0].shadow, ms.arrays[1].base),
        (12, Some(8), 4)
    );
    lift_struct::check(&fsh, &lsh).expect("shadow structural check passes");
    lift_mem::wrapper(&fsh, &lsh, "shadow").expect("shadow lift-mem builds");

    // Tampered overflow in `Lifted` must return Err cleanly (never panic).
    let mut bad_overflow = lg.clone();
    let arrs = &mut bad_overflow.memory.as_mut().expect("mem").memory.arrays;
    arrs[0].width = 8;
    arrs[0].bytes = u32::MAX;
    let mut extra = arrs[0].clone();
    extra.bytes = 1;
    arrs.push(extra);
    let err = lift_mem::wrapper(&fg, &bad_overflow, "overflow").expect_err("refused");
    assert!(err.to_string().contains("is not the checker's"), "{err}");

    // Mutating the padded `& 3` mask to `& 1` (too narrow) or `& 7` (too wide) is refused.
    let narrow = rewrite_lifted(&lg, false, false, |e| relit(e, 3, 1));
    assert!(lift_struct::check(&fg, &narrow).is_err(), "& 1 refused");
    let wide = rewrite_lifted(&lg, false, false, |e| relit(e, 3, 7));
    assert!(lift_struct::check(&fg, &wide).is_err(), "& 7 refused");
    let ww = wide.memory.as_ref().expect("mem");
    let bw = compile_mem(&wf::check(&ww.module).expect("wf"), ww.msize()).expect("compiles");
    assert!(
        !bw.stubs().is_empty(),
        "& 7 exceeds msize 4 and forces guards"
    );
}

/// #695 Tier 3 (Z3): padded non-power-of-2 constant tables prove across all 8
/// certificates with zero guard stubs, while OOB accesses at exact index
/// `len = 3` (inside `slot_len = 4`) are refuted by `bound`, `cfg load bound`,
/// `lift`, and `lift-sim`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn padded_const_table_certifies_and_refutes_oob_at_exact_len() {
    let s = z3();

    // 1. Positive: RV32IM guarded 3-entry forwarded load (all 8 certs prove).
    let (fg, lg) = both(&guard_rv32_ir(3));
    for cert in all_certs(&fg, &lg, "g3_rv32_fwd") {
        let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "g3_rv32_fwd {}: {:?}",
            cert.name,
            v.outcome
        );
    }

    // 2. Positive: x86-64 non-forwarded masked load on 3-entry table (all 8 certs prove).
    let (fm, lm) = both(&mask_ir(2, true));
    for cert in all_certs(&fm, &lm, "g3_x64_nonfwd") {
        let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "g3_x64_nonfwd {}: {:?}",
            cert.name,
            v.outcome
        );
    }

    // 3. Positive: written array + padded constant table (shadow at 8, msize 12).
    let (fsh, lsh) = both(&shadow_ir());
    let csh = lsh.checked().expect("checked");
    for cert in [
        cert_lift::lift(&fsh, &csh, &Io::of(&lsh), "shadow_g3").expect("lift"),
        lift_mem::wrapper(&fsh, &lsh, "shadow_g3").expect("lift-mem"),
        lift_struct::certificate(&fsh, &lsh, "shadow_g3").expect("lift-struct"),
        sim_lift::lift(&fsh, &lsh, "shadow_g3").expect("lift-sim"),
    ] {
        let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "shadow_g3 {}: {:?}",
            cert.name,
            v.outcome
        );
    }

    // 4. Negative OOB at exact index `len = 3` (`< slot_len = 4`) via `and %i, 3`:
    // R-MIR does NOT stop with SMem (3 < msize = 4), so only `bound` and `oob` refute!
    let f_oob_mask = llvm_ir::read(&mask_ir(3, true), "f").expect("checker reads OOB mask 3");
    assert_eq!(f_oob_mask.memory.as_ref().map(|m| m.msize), Some(4));
    let l_oob_mask = rewrite_lifted(&lm, true, false, |e| relit(e, 2, 3));
    let found = lift_struct::check(&f_oob_mask, &l_oob_mask).expect("structure holds");
    let bnd = found
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule load bound")
        .expect("load bound lemma");
    assert_refuted_at(
        &s,
        bnd,
        3,
        "load bound must refute index 3 on 3-entry table",
    );
    let c_oob = l_oob_mask.checked().expect("checked");
    let lift_oob = cert_lift::lift(&f_oob_mask, &c_oob, &Io::of(&l_oob_mask), "oob_mask_3")
        .expect("lift cert");
    assert_refuted_at(&s, &lift_oob, 3, "lift must refute index 3 via oob");
    let sim_oob = sim_lift::lift(&f_oob_mask, &l_oob_mask, "oob_mask_3").expect("sim cert");
    assert_refuted_at(&s, &sim_oob, 3, "lift-sim must refute index 3 via oob");

    // 5. Negative OOB at exact index `len = 3` (`< slot_len = 4`) via RV32IM `icmp ult %i, 4`:
    // Pair with a forged lifted program whose `if` guard also checks `4` (keeping `& 3`
    // intact) so the refutation isolates OOB at index 3 rather than a control-flow mismatch.
    let f_oob_guard = llvm_ir::read(&guard_rv32_ir(4), "f").expect("checker reads OOB guard 4");
    let lg_oob_4 = rewrite_lifted(&lg, false, true, |e| relit(e, 3, 4));
    let load = f_oob_guard
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| matches!(i.kind, Kind::Load { .. }))
        .expect("load");
    let cfg_bnd = lift_load::lemmas(&f_oob_guard, load)
        .expect("lemmas")
        .into_iter()
        .find(|c| c.name == "lift-rule cfg load bound")
        .expect("cfg load bound");
    assert_refuted_at(
        &s,
        &cfg_bnd,
        3,
        "cfg load bound must refute index 3 on 3-entry table",
    );
    let cg = lg_oob_4.checked().expect("checked");
    let lift_oob_g =
        cert_lift::lift(&f_oob_guard, &cg, &Io::of(&lg_oob_4), "oob_guard_4").expect("lift cert");
    assert_refuted_at(&s, &lift_oob_g, 3, "lift must refute guard 4 via oob");
    let sim_oob_g = sim_lift::lift(&f_oob_guard, &lg_oob_4, "oob_guard_4").expect("sim cert");
    assert_refuted_at(&s, &sim_oob_g, 3, "lift-sim must refute guard 4 via oob");

    // 6. Negative: narrowed mask `& 1` on valid 3-entry table refuted by `lift` and `lift-sim`
    // at index 2 (where `2 & 1 == 0 != 2`).
    let narrow = rewrite_lifted(&lg, false, false, |e| relit(e, 3, 1));
    let cn = narrow.checked().expect("checked");
    let lift_narrow = cert_lift::lift(&fg, &cn, &Io::of(&narrow), "narrow_1").expect("lift");
    assert_refuted_at(&s, &lift_narrow, 2, "lift must refute narrowed mask & 1");
    let sim_narrow = sim_lift::lift(&fg, &narrow, "narrow_1").expect("sim");
    assert_refuted_at(&s, &sim_narrow, 2, "lift-sim must refute narrowed mask & 1");
}
