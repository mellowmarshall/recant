//! Independent checker, dual-reader parity, near-miss refusal, semantic
//! mutant refutation, PISA-T mutant, and live cold Z3 proof suite for
//! untouched production
//! `recant_workloads::qgemm::Lcg::{next_u32, next_i16, next_i8}` on RV32IM
//! (#1368).

use crate::support::{prove, z3};
use crate::{key_gen_ir, qgemm_lcg_ir};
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
use recant_smt::sim_backend;
use recant_smt::sim_lift;
use std::time::Instant;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    qgemm_lcg_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, method: &str) -> (String, Func, Lifted) {
    let sym = qgemm_lcg_ir::lcg_method(ir, method);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker `{method}`: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter `{method}`: {e}"));
    (sym, f, l)
}

fn certs_for(f: &Func, l: &Lifted, label: &str) -> Vec<(&'static str, Certificate)> {
    let c_lift = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("Lcg memory");
    let c_mem = wf::check(&w.module).expect("checked mem");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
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
fn opt_in_qgemm_lcg_dual_readers_and_near_misses() {
    let ir0 = whole_dbg0();
    let ir2 = whole_dbg2();
    let shapes: [(&str, u32); 3] = [("next_u32", 32), ("next_i16", 16), ("next_i8", 8)];

    let mut total_certs = 0usize;
    for (tag, ir) in [("whole dbg0", ir0), ("whole dbg2", ir2)] {
        for (method, ret_w) in shapes {
            let (_, f, l) = both(ir, method);
            let label = format!("{tag} {method}");
            assert_eq!(f.rets, vec![ret_w, 32], "{label} checker rets");
            assert_eq!(l.out_widths, vec![ret_w, 32], "{label} lifter out_widths");
            assert_eq!(l.outputs.len(), 2, "{label} outputs");
            let fm = f.memory.as_ref().expect("checker memory");
            let lm = &l.memory.as_ref().expect("lifter memory").memory;
            assert_eq!(fm.msize, 1, "{label} checker msize");
            assert_eq!(lm.msize(), 1, "{label} lifter msize");
            assert_eq!(fm.words.len(), 1, "{label} checker words");
            assert_eq!(lm.words.len(), 1, "{label} lifter words");
            assert!(fm.words[0].stored && lm.words[0].stored, "{label} stored");

            let ca = certs_for(&f, &l, &label);
            let cb = certs_for(&f, &l, &label);
            assert_eq!(ca.len(), 8, "{label} cert count");
            for ((k, a), (_, b)) in ca.iter().zip(&cb) {
                assert_eq!(a.query, b.query, "{label} {k} deterministic");
                assert_eq!(a.lemmas.len(), b.lemmas.len(), "{label} {k} lemmas");
            }
            total_certs += ca.len();
        }
    }
    assert_eq!(total_certs, 48, "expected 48 deterministic certificates");

    // All 24 real-IR near misses must be refused by BOTH independent readers.
    let misses = qgemm_lcg_ir::near_misses(ir0);
    assert_eq!(misses.len(), 24);
    for m in &misses {
        let sym = qgemm_lcg_ir::lcg_method(ir0, m.method);
        let ce =
            llvm_ir::read(&m.ir, &sym).expect_err(&format!("checker must refuse `{}`", m.what));
        assert!(
            ce.contains(m.checker),
            "checker near miss `{}`: expected `{}` in `{ce}`",
            m.what,
            m.checker
        );
        let le =
            recant_lift::lift(&m.ir, &sym).expect_err(&format!("lifter must refuse `{}`", m.what));
        let lmsg = le.to_string();
        assert!(
            lmsg.contains(m.lifter),
            "lifter near miss `{}`: expected `{}` in `{lmsg}`",
            m.what,
            m.lifter
        );
    }

    // All 6 semantic IR mutants must fail `lift-struct` and build deterministic
    // `lift` and `lift-sim` queries against the original checker reading.
    let muts = qgemm_lcg_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    for m in &muts {
        let (sym, f_orig, _) = both(ir0, m.method);
        let l_mut = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` lifts: {e}", m.what));
        lift_struct::certificate(&f_orig, &l_mut, m.what)
            .expect_err(&format!("mutant `{}` must fail lift-struct", m.what));
        let c_mut = l_mut.checked().expect("mutant checked");
        let l1 = cert_lift::lift(&f_orig, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        let l2 = cert_lift::lift(&f_orig, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        assert_eq!(l1.query, l2.query, "mutant `{}` lift deterministic", m.what);
        let s1 = sim_lift::lift(&f_orig, &l_mut, m.what).expect("lift-sim");
        let s2 = sim_lift::lift(&f_orig, &l_mut, m.what).expect("lift-sim");
        assert_eq!(
            s1.query, s2.query,
            "mutant `{}` lift-sim deterministic",
            m.what
        );
    }

    // Mutating one compiled PISA-T instruction must be refused by `backend-sim`.
    let (_, _, l32) = both(ir0, "next_u32");
    let w32 = l32.memory.as_ref().expect("next_u32 memory");
    let c32 = wf::check(&w32.module).expect("checked");
    let mut bad_p = compile_mem(&c32, w32.msize()).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_p);
    let err = sim_backend::backend(&c32, &bad_p, "mutated-pisa")
        .expect_err(&format!("PISA-T mutant ({desc}) must fail backend-sim"));
    assert!(!err.to_string().is_empty(), "non-empty refusal for {desc}");
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qgemm_lcg_proves_and_mutants_refute_with_z3() {
    let t0 = Instant::now();
    let s = z3();
    let mut proved = 0usize;

    for (tag, ir) in [("whole dbg0", whole_dbg0()), ("whole dbg2", whole_dbg2())] {
        for method in qgemm_lcg_ir::METHODS {
            let (_, f, l) = both(ir, method);
            let label = format!("{tag} {method}");
            let certs = certs_for(&f, &l, &label);
            assert_eq!(certs.len(), 8);
            for (kind, cert) in certs {
                let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{label} {kind}: {e}"));
                assert!(
                    matches!(v.outcome, Outcome::Proved),
                    "{label} {kind}: {:?}",
                    v.outcome
                );
                println!(
                    "PROVED {label} {kind} ({:?}): {:.3} s, rlimit {}",
                    cert.claim, v.secs, v.rlimit
                );
                proved += 1;
            }
        }
    }
    assert_eq!(proved, 48, "expected 48/48 production certificates proved");

    let ir0 = whole_dbg0();
    let muts = qgemm_lcg_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    let mut refuted = 0usize;
    for m in &muts {
        let (sym, f_orig, _) = both(ir0, m.method);
        let l_mut = recant_lift::lift(&m.ir, &sym).expect("mutant lifts");
        let struct_err = lift_struct::certificate(&f_orig, &l_mut, m.what)
            .expect_err("mutant must fail lift-struct");
        let c_mut = l_mut.checked().expect("mutant checked");
        let lift_cert = cert_lift::lift(&f_orig, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        let vl = prove(&s, &lift_cert).expect("solver runs lift");
        let cex = match &vl.outcome {
            Outcome::Refuted(c) => c,
            other => panic!("mutant `{}` lift must refute, got {other:?}", m.what),
        };
        let sim_cert = sim_lift::lift(&f_orig, &l_mut, m.what).expect("lift-sim");
        let vs = prove(&s, &sim_cert).expect("solver runs lift-sim");
        let s_cex = match &vs.outcome {
            Outcome::Refuted(c) => c,
            other => panic!("mutant `{}` lift-sim must refute, got {other:?}", m.what),
        };
        println!(
            "REFUTED mutant `{}`: lift {:.3} s (rlimit {}, cex {:?}), lift-sim {:.3} s (rlimit {}, cex {:?}) | lift-struct: {struct_err}",
            m.what, vl.secs, vl.rlimit, &**cex, vs.secs, vs.rlimit, &**s_cex
        );
        refuted += 1;
    }
    assert_eq!(
        refuted, 6,
        "expected 6/6 semantic IR mutants refuted live on Z3"
    );

    // Mutate one compiled PISA-T instruction and confirm `backend-sim` refuses or refutes it.
    let (_, _, l32) = both(ir0, "next_u32");
    let w32 = l32.memory.as_ref().expect("next_u32 memory");
    let c32 = wf::check(&w32.module).expect("checked");
    let mut bad_p = compile_mem(&c32, w32.msize()).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_p);
    match sim_backend::backend(&c32, &bad_p, "mutated-pisa") {
        Err(why) => println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {why}"),
        Ok(cert) => {
            let v = prove(&s, &cert).expect("solver runs mutated backend-sim");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "PISA-T mutant ({desc}) must refute, got {:?}",
                v.outcome
            );
            println!(
                "REFUTED PISA-T mutant ({desc}): {:.3} s, rlimit {}",
                v.secs, v.rlimit
            );
        }
    }
    println!("TOTAL_Z3_SECS: {:.2}", t0.elapsed().as_secs_f64());
}
