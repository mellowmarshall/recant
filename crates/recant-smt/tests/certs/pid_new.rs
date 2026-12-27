//! Real-IR dual-reader parity, near-miss, semantic mutant, PISA-T mutant, and
//! Z3 certificate suite for untouched production
//! `recant_workloads::pid::PidQ15::new` on RV32IM (#1336).

#[path = "../../../recant-lift/tests/support/pid_new_ir.rs"]
mod pid_new_ir;

use crate::key_gen_ir;
use crate::support::{prove, z3};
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
use recant_smt::llvm_two64;
use recant_smt::sim_backend;
use recant_smt::sim_lift;
use std::time::Instant;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    pid_new_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone(dbg: u8) -> &'static str {
    pid_new_ir::standalone(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), dbg)
}

fn both(ir: &str) -> (String, Func, Lifted) {
    let sym = pid_new_ir::pid_new(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker PidQ15::new: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter PidQ15::new: {e}"));
    (sym, f, l)
}

fn all_certs(ir: &str, label: &str) -> Vec<Certificate> {
    let (_sym, f, l) = both(ir);
    let c_lift = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("PidQ15::new gains memory");
    let c_mem = wf::check(&w.module).expect("wrapped checked");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let bsim = sim_backend::backend(&c_mem, &p, label).expect("backend-sim");
    let bback =
        sim_backend::backend_back(&c_mem, &p, &format!("{label} back")).expect("backend-back-sim");
    vec![
        cert_lift::lift(&f, &c_lift, &Io::of(&l), label).expect("lift"),
        sim_lift::lift(&f, &l, label).expect("lift-sim"),
        lift_struct::certificate(&f, &l, label).expect("lift-struct"),
        lift_mem::wrapper(&f, &l, label).expect("lift-mem"),
        bsim,
        backend_cert::backend_back(&p, label).expect("backend-back"),
        bback,
    ]
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_pid_new_reads_refuses_near_misses_and_builds_certs() {
    for (label, ir) in [
        ("whole dbg0", whole_dbg0()),
        ("whole dbg2", whole_dbg2()),
        ("standalone dbg0", standalone(0)),
        ("standalone dbg2", standalone(2)),
    ] {
        let a = all_certs(ir, label);
        let b = all_certs(ir, label);
        assert_eq!(a.len(), 7, "{label}");
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.query, y.query, "{label} {:?} {}", x.claim, x.name);
        }
    }

    let ir = whole_dbg0();
    let sym = pid_new_ir::pid_new(ir);
    let nms = pid_new_ir::near_misses(ir);
    assert_eq!(nms.len(), 16);
    for nm in &nms {
        let top = llvm_ir::read(&nm.ir, &sym)
            .expect_err(&format!("expected checker refusal for `{}`", nm.what));
        if nm.two64_only {
            let two = llvm_two64::read(&nm.ir, &sym)
                .expect_err(&format!("expected llvm_two64 refusal for `{}`", nm.what));
            assert!(
                two.contains(nm.checker),
                "{}: expected {:?} in llvm_two64 refusal {:?}",
                nm.what,
                nm.checker,
                two
            );
        } else {
            assert!(
                top.contains(nm.checker),
                "{}: expected {:?} in checker refusal {:?}",
                nm.what,
                nm.checker,
                top
            );
        }
    }

    // Dropping the stated guarded panic precondition must be refused by `lift-struct`.
    let (_sym, f_orig, mut l_no_panic) = both(ir);
    assert_eq!(l_no_panic.panics.len(), 1);
    l_no_panic.panics.clear();
    let dropped_err = lift_struct::certificate(&f_orig, &l_no_panic, "dropped panic")
        .expect_err("dropping guarded panic precondition must be refused");
    assert!(
        dropped_err.contains("guarded panics"),
        "unexpected dropped-panic refusal: {dropped_err}"
    );

    // All 4 semantic mutants must be refused by `lift-struct` against the
    // production IR and build deterministic `lift` / `lift-sim` certificates.
    let muts = pid_new_ir::mutants(ir);
    assert_eq!(muts.len(), 4);
    for m in &muts {
        let l_mut = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` lifts: {e}", m.what));
        assert!(
            lift_struct::certificate(&f_orig, &l_mut, m.what).is_err(),
            "mutant `{}` must be refused by lift-struct",
            m.what
        );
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

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_pid_new_proves_and_mutants_refute_with_z3() {
    let t0 = Instant::now();
    let s = z3();
    let mut proved = 0usize;

    for (label, ir) in [
        ("whole dbg0", whole_dbg0()),
        ("whole dbg2", whole_dbg2()),
        ("standalone dbg0", standalone(0)),
        ("standalone dbg2", standalone(2)),
    ] {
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
                "PROVED {label} {:?} ({} lemmas): {:.3} s, rlimit {}",
                cert.claim,
                cert.lemmas.len(),
                v.secs,
                v.rlimit
            );
            proved += 1;
        }
    }
    assert_eq!(proved, 28, "expected 28/28 production certificates proved");

    // Refute all 4 semantic IR mutants live on Z3 (`lift` and `lift-sim`).
    let ir = whole_dbg0();
    let (sym, f_orig, l_orig) = both(ir);
    let muts = pid_new_ir::mutants(ir);
    assert_eq!(muts.len(), 4);
    let mut refuted = 0usize;
    for m in &muts {
        let l_mut = recant_lift::lift(&m.ir, &sym).expect("mutant lifts");
        let c_mut = l_mut.checked().expect("mutant checked");
        let lift_cert = cert_lift::lift(&f_orig, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        let sim_cert = sim_lift::lift(&f_orig, &l_mut, m.what).expect("lift-sim");
        let vl = prove(&s, &lift_cert).expect("solver runs lift");
        let vs = prove(&s, &sim_cert).expect("solver runs lift-sim");
        assert!(
            matches!(vl.outcome, Outcome::Refuted(_)),
            "mutant `{}` lift must refute, got {:?}",
            m.what,
            vl.outcome
        );
        assert!(
            matches!(vs.outcome, Outcome::Refuted(_)),
            "mutant `{}` lift-sim must refute, got {:?}",
            m.what,
            vs.outcome
        );
        println!(
            "REFUTED mutant `{}`: lift {:.3} s / lift-sim {:.3} s",
            m.what, vl.secs, vs.secs
        );
        refuted += 1;
    }
    assert_eq!(refuted, 4, "expected 4/4 semantic mutants refuted");

    // Mutate one compiled PISA-T instruction and confirm `backend-sim` refuses or refutes it.
    let w = l_orig.memory.as_ref().expect("PidQ15::new memory");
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
    let mutated = mutated.expect("mutatable PISA-T instruction in PidQ15::new");
    match sim_backend::backend(&c_mem, &bad_p, "pid_new pisat mutant") {
        Err(e) => println!("REFUSED PISA-T mutant ({mutated}): {e}"),
        Ok(cert) => {
            let v = prove(&s, &cert).expect("solver runs PISA-T mutant");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "PISA-T mutant ({mutated}) must refute, got {:?}",
                v.outcome
            );
            println!("REFUTED PISA-T mutant ({mutated}): {:.3} s", v.secs);
        }
    }

    println!(
        "PidQ15::new summary: {proved}/28 proved, {refuted}/4 semantic mutants refuted, 1 PISA-T mutant caught in {:.2} s",
        t0.elapsed().as_secs_f64()
    );
}
