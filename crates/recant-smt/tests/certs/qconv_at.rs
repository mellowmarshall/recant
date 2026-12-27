//! Independent checker, dual-reader parity, near-miss refusal, semantic mutant
//! refutation, PISA-T mutant, and cold Z3 5.3.3 proof suite for untouched
//! production `recant_workloads::qconv::QTensor::at` and
//! `recant_workloads::qconv::Filter::at` on RV32IM (#1458).

use crate::support::{prove, z3};
use crate::{key_gen_ir, qconv_at_ir};
use recant_backend::compile_mem;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_mem;
use recant_smt::lift_struct;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::lower_cert;
use recant_smt::rmir::Target;
use recant_smt::sim_backend;
use recant_smt::sim_invert;
use recant_smt::sim_lift;
use recant_smt::sim_lower;
use std::time::Instant;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    qconv_at_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str, cap: u32) -> (qconv_at_ir::AtInfo, Func, Lifted) {
    let info = qconv_at_ir::inspect(ir, sym);
    let spec = info.spec();
    let f = llvm_ir::read_with(ir, sym, &[(&spec, cap)])
        .unwrap_or_else(|e| panic!("checker read `{sym}`: {e}"));
    let l = recant_lift::lift_with(ir, sym, &[(&spec, cap)])
        .unwrap_or_else(|e| panic!("lifter `{sym}`: {e}"));
    (info, f, l)
}

fn certs_for(f: &Func, l: &Lifted, label: &str) -> Vec<(&'static str, Certificate)> {
    let c_lift = l.checked().expect("checked scalar");
    let w = l.memory.as_ref().expect("wrapped memory");
    let c_mem = wf::check(&w.module).expect("checked mem");
    let core_prog = recant_ast::lower::lower(&w.program).expect("core terms");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let fwd_fb = sim_backend::fallbacks(&c_mem, &p, false).expect("fwd fallbacks");
    let bwd_fb = sim_backend::backward_fallbacks(&c_mem, &p).expect("bwd fallbacks");
    assert_eq!(
        (fwd_fb.spans, fwd_fb.paths, fwd_fb.links, fwd_fb.transfers),
        (0, 0, 0, 0),
        "{label}: zero forward backend fallbacks"
    );
    assert_eq!(
        (bwd_fb.spans, bwd_fb.paths, bwd_fb.links, bwd_fb.transfers),
        (0, 0, 0, 0),
        "{label}: zero backward backend fallbacks"
    );
    vec![
        (
            "lift",
            cert_lift::lift(f, &c_lift, &Io::of(l), label).expect("lift"),
        ),
        ("lift-sim", sim_lift::lift(f, l, label).expect("lift-sim")),
        (
            "lift-struct",
            lift_struct::certificate(f, l, label).expect("lift-struct"),
        ),
        (
            "lift-mem",
            lift_mem::wrapper(f, l, label).expect("lift-mem"),
        ),
        (
            "invert-sim",
            sim_invert::invert(&c_mem, Target::Main, label).expect("invert-sim"),
        ),
        (
            "lower",
            lower_cert::lower(&core_prog, &c_mem, Target::Main, label).expect("lower"),
        ),
        (
            "lower-sim",
            sim_lower::lower_sim(&core_prog, &c_mem, Target::Main, label).expect("lower-sim"),
        ),
        (
            "backend",
            backend_cert::backend(&c_mem, &p, label).expect("backend"),
        ),
        (
            "backend-sim",
            sim_backend::backend(&c_mem, &p, label).expect("backend-sim"),
        ),
        (
            "backend-back",
            backend_cert::backend_back(&p, label).expect("backend-back"),
        ),
        (
            "backend-back-sim",
            sim_backend::backend_back(&c_mem, &p, &format!("{label} back"))
                .expect("backend-back-sim"),
        ),
    ]
}

fn mutate_one_pisa_instr(p: &mut recant_backend::Compiled) -> String {
    for word in &mut p.program.machine.prog {
        match recant_emu::encoding::decode(*word) {
            Instr::Addi { d, imm } if imm != 0 => {
                let next = imm.wrapping_add(1);
                *word = recant_emu::encoding::encode(Instr::Addi { d, imm: next });
                return format!("Addi d={d} imm={imm}->{next}");
            }
            Instr::Xori { d, imm } if imm != 0 => {
                let next = imm ^ 1;
                *word = recant_emu::encoding::encode(Instr::Xori { d, imm: next });
                return format!("Xori d={d} imm={imm}->{next}");
            }
            Instr::Xor { d, s } if d != s => {
                *word = recant_emu::encoding::encode(Instr::Xor { d, s: d });
                return format!("Xor d={d} s={s}->{d}");
            }
            _ => {}
        }
    }
    panic!("no mutable PISA-T instruction found")
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qconv_at_dual_readers_near_misses_and_mutants() {
    let ir0 = whole_dbg0();
    let ir2 = whole_dbg2();

    let mut total_certs = 0usize;
    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        let qsym = qconv_at_ir::qtensor_at(ir);
        let fsym = qconv_at_ir::filter_at(ir);
        for (kind, sym) in [
            ("QTensor::at", qsym.as_str()),
            ("Filter::at", fsym.as_str()),
        ] {
            let label = format!("{tag} {kind}");
            let (info, f, l) = both(ir, sym, 16);
            assert_eq!(f.rets, vec![8], "{label} checker rets");
            assert_eq!(l.out_widths, vec![8], "{label} lifter out_widths");
            assert_eq!(f.slices.len(), 1, "{label} checker slice");
            assert_eq!(l.slices.len(), 1, "{label} lifter slice");
            assert_eq!(f.slices[0].ptr, info.spec(), "{label} slice ptr");
            assert_eq!(f.slices[0].len, info.len_ssa, "{label} slice len");
            assert_eq!(f.slices[0].capacity, 16, "{label} slice cap");

            let fm = f.memory.as_ref().expect("checker memory");
            let lm = &l.memory.as_ref().expect("lifter memory").memory;
            assert_eq!(fm.arrays.len(), 2, "{label} two disjoint regions");
            assert_eq!(fm.arrays[0].base, 0);
            assert_eq!(fm.arrays[1].base, info.struct_bytes / 4);
            assert_eq!(fm.msize, lm.msize(), "{label} msize parity");
            assert_eq!(fm.msize, info.struct_bytes / 4 + 16, "{label} msize");

            let certs_a = certs_for(&f, &l, &label);
            let certs_b = certs_for(&f, &l, &label);
            assert_eq!(certs_a.len(), 11, "{label} 11 certificate classes");
            for ((k, a), (_, b)) in certs_a.iter().zip(&certs_b) {
                assert_eq!(a.query, b.query, "{label} {k} deterministic");
            }
            // Verify explicit `mem[self + L] <= capacity` precondition in lift, lift-sim,
            // lift-mem, and lift-struct's `lift-rule slice load bound`.
            let q_lift = &certs_a[0].1.query;
            let q_sim = &certs_a[1].1.query;
            let st_lemmas = &certs_a[2].1.lemmas;
            let q_mem = &certs_a[3].1.query;
            assert!(
                q_lift.contains(":named pre_slice_p4") && q_lift.contains("(_ bv16 32)"),
                "{label}: lift missing pre_slice"
            );
            assert!(
                q_sim.contains(":named pre_e_slice_p4") && q_sim.contains("(_ bv16 32)"),
                "{label}: lift-sim missing pre_slice"
            );
            assert!(
                q_mem.contains(":named pre_slice_word_0")
                    && q_mem.contains(&format!(
                        "(bvule (select m (_ bv{} 32)) (_ bv16 32))",
                        info.len_off / 4
                    )),
                "{label}: lift-mem missing explicit mem[self + L] <= capacity precondition"
            );
            assert!(
                st_lemmas
                    .iter()
                    .any(|c| c.name == "lift-rule slice load bound"),
                "{label}: lift-struct missing slice load bound lemma"
            );
            total_certs += certs_a.len();
        }
    }
    assert_eq!(total_certs, 44, "44 deterministic production certificates");

    // Dropping panic or slice preconditions must fail `lift-struct` / `lift`.
    let qsym = qconv_at_ir::qtensor_at(ir0);
    let (qinfo, f_orig, l_orig) = both(ir0, &qsym, 16);
    let mut no_panic = l_orig.clone();
    no_panic.panics.clear();
    assert!(
        lift_struct::certificate(&f_orig, &no_panic, "no-panic")
            .expect_err("dropping panic precondition must fail lift-struct")
            .contains("guarded panics")
    );
    let mut no_slice = l_orig.clone();
    no_slice.slices.clear();
    assert!(
        lift_struct::certificate(&f_orig, &no_slice, "no-slice")
            .expect_err("dropping slice precondition must fail lift-struct")
            .contains("slice preconditions")
    );

    // All 33 real-IR near misses must be refused by the independent checker.
    let misses = qconv_at_ir::near_misses(ir0);
    assert_eq!(misses.len(), 33);
    for m in &misses {
        let opts: Vec<(&str, u32)> = m
            .spec
            .as_deref()
            .map(|s| vec![(s, m.cap)])
            .unwrap_or_default();
        let e = llvm_ir::read_with(&m.ir, &qsym, &opts)
            .expect_err(&format!("checker must refuse near miss `{}`", m.what));
        assert!(
            e.contains(m.checker),
            "near miss `{}`: expected `{}` in `{e}`",
            m.what,
            m.checker
        );
    }
    let qspec = qinfo.spec();
    let alt_spec = format!("{}@0:{}", qinfo.self_param, qinfo.len_off);
    assert!(
        llvm_ir::read_with(ir0, &qsym, &[(&qspec, 16), (&alt_spec, 16)])
            .expect_err("multiple field slices on same region")
            .contains("multiple field-slice declarations")
    );
    assert!(
        llvm_ir::read_with(ir0, &qsym, &[(&qspec, 16), (&qspec, 16)])
            .expect_err("duplicate field slice key")
            .contains("duplicate field-slice capacity")
    );

    // All 6 semantic IR mutants must fail `lift-struct` against the original IR
    // and produce deterministic `lift` and `lift-sim` queries.
    let fsym = qconv_at_ir::filter_at(ir0);
    let (_, f_filter, _) = both(ir0, &fsym, 16);
    let muts = qconv_at_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    for m in &muts {
        let f_ref = if m.is_filter { &f_filter } else { &f_orig };
        let l_mut = recant_lift::lift_with(&m.ir, &m.sym, &[(&m.spec, 16)])
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        lift_struct::certificate(f_ref, &l_mut, m.what)
            .expect_err(&format!("mutant `{}` must fail lift-struct", m.what));
        let c_mut = l_mut.checked().expect("mutant checked");
        let l1 = cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        let l2 = cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        assert_eq!(l1.query, l2.query, "mutant `{}` lift deterministic", m.what);
        let s1 = sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim");
        let s2 = sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim");
        assert_eq!(
            s1.query, s2.query,
            "mutant `{}` lift-sim deterministic",
            m.what
        );
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qconv_at_proves_all_certs_and_refutes_mutants_on_cold_z3() {
    let t0 = Instant::now();
    let s = z3();
    let ir0 = whole_dbg0();
    let ir2 = whole_dbg2();
    let mut proved = 0usize;

    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        let qsym = qconv_at_ir::qtensor_at(ir);
        let fsym = qconv_at_ir::filter_at(ir);
        for (kind, sym) in [
            ("QTensor::at", qsym.as_str()),
            ("Filter::at", fsym.as_str()),
        ] {
            let label = format!("{tag} {kind}");
            let (_, f, l) = both(ir, sym, 16);
            for (cname, cert) in certs_for(&f, &l, &label) {
                let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{label} {cname}: {e}"));
                assert!(
                    matches!(v.outcome, Outcome::Proved),
                    "{label} {cname}: {:?}",
                    v.outcome
                );
                println!(
                    "PROVED {label} {cname}: {:.3} s, rlimit {}",
                    v.secs, v.rlimit
                );
                proved += 1;
            }
        }
    }
    assert_eq!(proved, 44, "expected 44/44 production certificates proved");

    // Also prove non-power-of-2 capacity (cap = 12, padded slot_len = 16).
    let qsym = qconv_at_ir::qtensor_at(ir0);
    let (_, f12, l12) = both(ir0, &qsym, 12);
    let c12 = l12.checked().expect("checked cap12");
    for (cname, cert) in [
        (
            "lift",
            cert_lift::lift(&f12, &c12, &Io::of(&l12), "cap12").expect("lift"),
        ),
        (
            "lift-sim",
            sim_lift::lift(&f12, &l12, "cap12").expect("lift-sim"),
        ),
        (
            "lift-struct",
            lift_struct::certificate(&f12, &l12, "cap12").expect("lift-struct"),
        ),
        (
            "lift-mem",
            lift_mem::wrapper(&f12, &l12, "cap12").expect("lift-mem"),
        ),
    ] {
        let v = prove(&s, &cert).unwrap_or_else(|e| panic!("cap12 {cname}: {e}"));
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "cap12 {cname}: {:?}",
            v.outcome
        );
        println!(
            "PROVED dbg0 QTensor::at cap=12 {cname}: {:.3} s, rlimit {}",
            v.secs, v.rlimit
        );
        proved += 1;
    }
    assert_eq!(proved, 48, "expected 48/48 certificates proved");

    // Dropping `pre_slice` (`mem[self + L] <= capacity`) must refute live on Z3 in both `lift` and `lift-sim`!
    let (_, f_orig, l_orig) = both(ir0, &qsym, 16);
    let c_orig = l_orig.checked().expect("checked");
    let mut dropped_pre =
        cert_lift::lift(&f_orig, &c_orig, &Io::of(&l_orig), "drop-pre-slice").expect("lift");
    assert!(dropped_pre.query.contains("(bvule p4 (_ bv16 32))"));
    dropped_pre.query = dropped_pre.query.replace("(bvule p4 (_ bv16 32))", "true");
    let vp = prove(&s, &dropped_pre).expect("z3 drop-pre-slice");
    let pcex = match &vp.outcome {
        Outcome::Refuted(c) => c,
        other => panic!("dropped pre_slice lift must refute, got {other:?}"),
    };
    println!(
        "REFUTED dropped pre_slice lift (len <= cap): {:.3} s, rlimit {}, cex {:?}",
        vp.secs, vp.rlimit, &**pcex
    );
    let mut dropped_sim = sim_lift::lift(&f_orig, &l_orig, "drop-pre-slice-sim").expect("lift-sim");
    assert!(dropped_sim.query.contains("(bvule e_p4 (_ bv16 32))"));
    dropped_sim.query = dropped_sim
        .query
        .replace("(bvule e_p4 (_ bv16 32))", "true");
    let vps = prove(&s, &dropped_sim).expect("z3 drop-pre-slice-sim");
    let pscex = match &vps.outcome {
        Outcome::Refuted(c) => c,
        other => panic!("dropped pre_slice lift-sim must refute, got {other:?}"),
    };
    println!(
        "REFUTED dropped pre_slice lift-sim (len <= cap): {:.3} s, rlimit {}, cex {:?}",
        vps.secs, vps.rlimit, &**pscex
    );

    // Refute ALL 6/6 real-IR semantic mutants live on Z3 (`lift` AND `lift-sim`)!
    let fsym = qconv_at_ir::filter_at(ir0);
    let (_, f_filter, _) = both(ir0, &fsym, 16);
    let muts = qconv_at_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    for m in &muts {
        let f_ref = if m.is_filter { &f_filter } else { &f_orig };
        let l_mut = recant_lift::lift_with(&m.ir, &m.sym, &[(&m.spec, 16)]).expect("mutant lifts");
        let struct_err = lift_struct::certificate(f_ref, &l_mut, m.what)
            .expect_err("mutant must fail lift-struct");
        let c_mut = l_mut.checked().expect("mutant checked");
        let lift_cert = cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        let vl = prove(&s, &lift_cert).expect("z3 mutant lift");
        let cex_l = match &vl.outcome {
            Outcome::Refuted(c) => c,
            other => panic!("mutant `{}` lift must refute, got {other:?}", m.what),
        };
        let sim_cert = sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim");
        let vs = prove(&s, &sim_cert).expect("z3 mutant lift-sim");
        let cex_s = match &vs.outcome {
            Outcome::Refuted(c) => c,
            other => panic!("mutant `{}` lift-sim must refute, got {other:?}", m.what),
        };
        println!(
            "REFUTED mutant `{}`: lift {:.3} s (rlimit {}, cex {:?}), lift-sim {:.3} s (rlimit {}, cex {:?}) [lift-struct: {struct_err}]",
            m.what, vl.secs, vl.rlimit, &**cex_l, vs.secs, vs.rlimit, &**cex_s
        );
    }

    // Mutate one compiled PISA-T instruction and confirm `backend-sim` refuses or refutes it.
    let w = l_orig.memory.as_ref().expect("QTensor::at memory");
    let c_mem = wf::check(&w.module).expect("checked");
    let mut bad_p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_p);
    match sim_backend::backend(&c_mem, &bad_p, "mutated-pisa") {
        Err(why) => println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {why}"),
        Ok(cert) => {
            let v = prove(&s, &cert).expect("solver runs mutated backend-sim");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "PISA-T mutant ({desc}) must refute, got {:?}",
                v.outcome
            );
            println!("REFUTED PISA-T mutant ({desc}): {:.3} s", v.secs);
        }
    }
    println!("TOTAL_Z3_SECS: {:.2}", t0.elapsed().as_secs_f64());
}
