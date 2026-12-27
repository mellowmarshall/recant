//! Independent checker, dual-reader parity, near-miss refusal, semantic
//! mutant refutation, PISA-T mutant, and live Z3 proof suite for untouched
//! production `recant_workloads::qconv::QTensor::new` on RV32IM (#1340).

use crate::support::{prove, z3};
use crate::{key_gen_ir, qtensor_new_ir};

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
    qtensor_new_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str) -> (String, Func, Lifted) {
    let sym = qtensor_new_ir::qtensor_new(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker read `{sym}`: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter `{sym}`: {e}"));
    (sym, f, l)
}

fn certs_for(f: &Func, l: &Lifted, label: &str) -> Vec<Certificate> {
    let c_lift = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("QTensor::new memory");
    let c_mem = wf::check(&w.module).expect("checked mem");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let bsim = sim_backend::backend(&c_mem, &p, label).expect("backend-sim");
    let bback =
        sim_backend::backend_back(&c_mem, &p, &format!("{label} back")).expect("backend-back-sim");
    vec![
        cert_lift::lift(f, &c_lift, &Io::of(l), label).expect("lift"),
        sim_lift::lift(f, l, label).expect("lift-sim"),
        lift_struct::certificate(f, l, label).expect("lift-struct"),
        lift_mem::wrapper(f, l, label).expect("lift-mem"),
        bsim,
        backend_cert::backend_back(&p, label).expect("backend-back"),
        bback,
    ]
}

fn all_certs(ir: &str, label: &str) -> Vec<Certificate> {
    let (_, f, l) = both(ir);
    certs_for(&f, &l, label)
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qtensor_new_dual_readers_and_near_misses() {
    let ir = whole_dbg0();
    let (sym, f_orig, mut l_no_panic) = both(ir);
    let (_, f_dbg2, l_dbg2) = both(whole_dbg2());
    for (label, f, l) in [
        ("whole dbg0", &f_orig, &l_no_panic),
        ("whole dbg2", &f_dbg2, &l_dbg2),
    ] {
        assert_eq!(f.rets, vec![32, 32, 32, 32, 32, 32, 32, 8], "{label} rets");
        assert_eq!(l.outputs.len(), 8, "{label} outputs");
        assert_eq!(l.panics.len(), 1, "{label} panics");
        let certs_a = certs_for(f, l, label);
        let certs_b = certs_for(f, l, label);
        assert_eq!(certs_a.len(), 7, "{label} cert count");
        for (a, b) in certs_a.iter().zip(&certs_b) {
            assert_eq!(a.query, b.query, "{label} {:?} deterministic", a.claim);
        }
    }

    // Dropping the guarded `assert_eq!` panic precondition must fail `lift-struct`.
    assert_eq!(l_no_panic.panics.len(), 1);
    l_no_panic.panics.clear();
    let dropped_err = lift_struct::certificate(&f_orig, &l_no_panic, "dropped-panic")
        .expect_err("dropping panic precondition must fail lift-struct");
    assert!(
        dropped_err.contains("guarded panics"),
        "unexpected dropped-panic refusal: {dropped_err}"
    );

    // Every semantic mutant must fail `lift-struct` against the original IR,
    // and output-changing mutants must build deterministic `lift`/`lift-sim` certs.
    let muts = qtensor_new_ir::mutants(ir);
    assert_eq!(muts.len(), 4);
    for m in &muts {
        let l_mut = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` lifts: {e}", m.what));
        lift_struct::certificate(&f_orig, &l_mut, m.what)
            .expect_err(&format!("mutant `{}` must fail lift-struct", m.what));
        if m.changes_output {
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
    }

    // All 16 real-IR near misses must be refused by the independent checker.
    let misses = qtensor_new_ir::near_misses(ir);
    assert_eq!(misses.len(), 16);
    for m in &misses {
        let e = llvm_ir::read(&m.ir, &sym)
            .expect_err(&format!("checker must refuse near miss `{}`", m.what));
        assert!(
            e.contains(m.checker),
            "near miss `{}`: expected `{}` in `{e}`",
            m.what,
            m.checker
        );
    }
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qtensor_new_proves_and_mutants_refute_with_z3() {
    let t0 = Instant::now();
    let s = z3();
    let mut proved = 0usize;

    for (label, ir) in [("whole dbg0", whole_dbg0()), ("whole dbg2", whole_dbg2())] {
        let certs = all_certs(ir, label);
        assert_eq!(certs.len(), 7);
        for cert in certs {
            let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{label} {:?}: {e}", cert.claim));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{label} {:?}: {:?}",
                cert.claim,
                v.outcome
            );
            println!(
                "PROVED {label} {:?}: {:.3} s, rlimit {}",
                cert.claim, v.secs, v.rlimit
            );
            proved += 1;
        }
    }
    assert_eq!(proved, 14, "expected 14/14 production certificates proved");

    // Refute all 3 output-changing semantic IR mutants live on Z3 (`lift`),
    // and verify all 4/4 semantic mutants (including the panic-guard mutant)
    // are refused by `lift-struct`.
    let ir = whole_dbg0();
    let (sym, f_orig, l_orig) = both(ir);
    let muts = qtensor_new_ir::mutants(ir);
    assert_eq!(muts.len(), 4);
    let mut refuted = 0usize;
    let mut struct_only = 0usize;
    for m in &muts {
        let l_mut = recant_lift::lift(&m.ir, &sym).expect("mutant lifts");
        let struct_err = lift_struct::certificate(&f_orig, &l_mut, m.what)
            .expect_err("mutant must fail lift-struct");
        if m.changes_output {
            let c_mut = l_mut.checked().expect("mutant checked");
            let lift_cert =
                cert_lift::lift(&f_orig, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
            let vl = prove(&s, &lift_cert).expect("solver runs lift");
            let cex = match &vl.outcome {
                Outcome::Refuted(c) => c,
                other => panic!("mutant `{}` lift must refute, got {other:?}", m.what),
            };
            println!(
                "REFUTED mutant `{}`: lift {:.3} s, rlimit {}, cex {:?} (lift-struct: {struct_err})",
                m.what, vl.secs, vl.rlimit, &**cex
            );
            refuted += 1;
        } else {
            println!(
                "REFUSED panic-guard mutant `{}` by lift-struct: {struct_err}",
                m.what
            );
            struct_only += 1;
        }
    }
    assert_eq!(refuted, 3, "expected 3/3 output mutants refuted live on Z3");
    assert_eq!(
        struct_only, 1,
        "expected 1/1 panic-guard mutant caught by lift-struct"
    );

    // Mutate one compiled PISA-T instruction and confirm `backend-sim` refuses or refutes it.
    let w = l_orig.memory.as_ref().expect("QTensor::new memory");
    let c_mem = wf::check(&w.module).expect("checked");
    let mut bad_p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let mut mutated = None;
    for word in &mut bad_p.program.machine.prog {
        match recant_emu::encoding::decode(*word) {
            Instr::Addi { d, imm } if imm != 0 => {
                let next = imm.wrapping_add(1);
                *word = recant_emu::encoding::encode(Instr::Addi { d, imm: next });
                mutated = Some(format!("Addi d={d} imm={imm}->{next}"));
                break;
            }
            Instr::Xori { d, imm } if imm != 0 => {
                let next = imm ^ 1;
                *word = recant_emu::encoding::encode(Instr::Xori { d, imm: next });
                mutated = Some(format!("Xori d={d} imm={imm}->{next}"));
                break;
            }
            Instr::Xor { d, s } if d != s => {
                *word = recant_emu::encoding::encode(Instr::Xor { d, s: d });
                mutated = Some(format!("Xor d={d} s={s}->{d}"));
                break;
            }
            _ => {}
        }
    }
    let desc = mutated.expect("mutated one PISA-T instruction");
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
