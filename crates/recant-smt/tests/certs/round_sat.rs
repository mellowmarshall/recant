//! Independent checker, dual-reader parity, near-miss refusal, semantic
//! mutant refutation, PISA-T mutant refusal, and live cold Z3 proof suite for
//! untouched production `recant_workloads::fir::round_sat_q15` and
//! `recant_workloads::iir::round_sat_q14` on RV32IM (#1383).

use crate::key_gen_ir;
use crate::round_sat_ir::{self, Reading};
use crate::support::{prove, z3};
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_smt::backend_cert;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_struct;
use recant_smt::lift_two64;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_two64;
use recant_smt::lower_cert;
use recant_smt::rmir::Target;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::sim_invert;
use recant_smt::sim_lift;
use recant_smt::sim_lower;
use std::time::Instant;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    round_sat_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, module: &str, func: &str) -> (String, Func, Lifted) {
    let sym = round_sat_ir::symbol(ir, module, func);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker `{module}::{func}`: {e}"));
    let l =
        recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter `{module}::{func}`: {e}"));
    (sym, f, l)
}

fn certs_for(f: &Func, l: &Lifted, label: &str) -> Vec<(&'static str, Certificate)> {
    let c = l.checked().expect("checked");
    let terms = recant_ast::lower::lower(&l.program).expect("core terms");
    let p = recant_backend::compile(&c).expect("compiles");
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&c, &p, back).expect("fallbacks"),
            Fallbacks::default(),
            "{label}: zero backend fallbacks (back={back})"
        );
    }
    vec![
        (
            "lift",
            cert_lift::lift(f, &c, &Io::of(l), label).expect("lift"),
        ),
        ("lift-sim", sim_lift::lift(f, l, label).expect("lift-sim")),
        (
            "lift-struct",
            lift_struct::certificate(f, l, label).expect("lift-struct"),
        ),
        (
            "invert",
            cert::invert(&c, Target::Main, label).expect("invert"),
        ),
        (
            "invert-sim",
            sim_invert::invert(&c, Target::Main, label).expect("invert-sim"),
        ),
        (
            "lower",
            lower_cert::lower(&terms, &c, Target::Main, label).expect("lower"),
        ),
        (
            "lower-sim",
            sim_lower::lower_sim(&terms, &c, Target::Main, label).expect("lower-sim"),
        ),
        (
            "backend",
            backend_cert::backend(&c, &p, label).expect("backend"),
        ),
        (
            "backend-sim",
            sim_backend::backend(&c, &p, label).expect("backend-sim"),
        ),
        (
            "backend-back",
            backend_cert::backend_back(&p, label).expect("backend-back"),
        ),
        (
            "backend-back-sim",
            sim_backend::backend_back(&c, &p, &format!("{label} back")).expect("backend-back-sim"),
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
fn opt_in_round_sat_dual_readers_and_near_misses() {
    let ir0 = whole_dbg0();
    let ir2 = whole_dbg2();
    let want_lemmas: Vec<String> = ["add", "ashr", "smax", "smin", "trunc"]
        .iter()
        .map(|r| format!("lift-rule two-word {r}"))
        .collect();

    let mut total_certs = 0usize;
    for (tag, ir) in [("whole dbg0", ir0), ("whole dbg2", ir2)] {
        for (module, func, _) in round_sat_ir::TARGETS {
            let (_, f, l) = both(ir, module, func);
            let label = format!("{tag} {module}::{func}");
            let params: Vec<u32> = f.params.iter().map(|p| p.width).collect();
            assert_eq!(params, [32, 32], "{label} checker params");
            assert_eq!(l.inputs, [32, 32], "{label} lifter inputs");
            assert_eq!(f.rets, [16], "{label} checker rets");
            assert_eq!(l.out_widths, [16], "{label} lifter out_widths");
            assert_eq!(f.groups.len(), 5, "{label} two-word group count");
            let mut got_lemmas: Vec<String> = lift_two64::lemmas(&f)
                .expect("two-word lemmas")
                .into_iter()
                .map(|c| c.name)
                .collect();
            got_lemmas.sort();
            assert_eq!(got_lemmas, want_lemmas, "{label} two-word lemma set");

            let ca = certs_for(&f, &l, &label);
            let cb = certs_for(&f, &l, &label);
            assert_eq!(ca.len(), 11, "{label} cert count");
            for ((k, a), (_, b)) in ca.iter().zip(&cb) {
                assert_eq!(a.query, b.query, "{label} {k} deterministic");
                assert_eq!(a.lemmas.len(), b.lemmas.len(), "{label} {k} lemmas");
            }
            total_certs += ca.len();
        }
    }
    assert_eq!(total_certs, 44, "expected 44 deterministic certificates");

    let misses = round_sat_ir::near_misses(ir0);
    assert_eq!(misses.len(), 24);
    for m in &misses {
        let sym = round_sat_ir::symbol(ir0, m.module, m.func);
        let ce_whole =
            llvm_ir::read(&m.ir, &sym).expect_err(&format!("checker must refuse `{}`", m.what));
        let le_whole = recant_lift::lift(&m.ir, &sym)
            .expect_err(&format!("lifter must refuse `{}`", m.what))
            .to_string();
        let (ce, le) = match m.reading {
            Reading::Whole => (ce_whole, le_whole),
            Reading::TwoWord => {
                assert!(
                    ce_whole.contains("type `i64`"),
                    "checker whole `{}`: {ce_whole}",
                    m.what
                );
                assert!(
                    le_whole.contains("type `i64`"),
                    "lifter whole `{}`: {le_whole}",
                    m.what
                );
                (
                    llvm_two64::read(&m.ir, &sym)
                        .expect_err(&format!("checker two64 must refuse `{}`", m.what)),
                    recant_lift::two64::read(&m.ir, &sym)
                        .expect_err(&format!("lifter two64 must refuse `{}`", m.what))
                        .to_string(),
                )
            }
        };
        let want_c = m.expected(true);
        let want_l = m.expected(false);
        assert!(
            ce.contains(want_c),
            "checker near miss `{}`: expected `{want_c}` in `{ce}`",
            m.what
        );
        assert!(
            le.contains(want_l),
            "lifter near miss `{}`: expected `{want_l}` in `{le}`",
            m.what
        );
    }

    let muts = round_sat_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    for m in &muts {
        let (sym, f_orig, _) = both(ir0, m.module, m.func);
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

    let (_, _, l_fir) = both(ir0, "fir", "round_sat_q15");
    let c_fir = l_fir.checked().expect("checked");
    let mut bad_p = recant_backend::compile(&c_fir).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_p);
    let err = sim_backend::backend(&c_fir, &bad_p, "mutated-pisa")
        .expect_err(&format!("PISA-T mutant ({desc}) must fail backend-sim"));
    assert!(!err.to_string().is_empty(), "non-empty refusal for {desc}");
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_round_sat_proves_and_mutants_refute_with_z3() {
    let t0 = Instant::now();
    let s = z3();
    let mut proved = 0usize;

    for (tag, ir) in [("whole dbg0", whole_dbg0()), ("whole dbg2", whole_dbg2())] {
        for (module, func, _) in round_sat_ir::TARGETS {
            let (_, f, l) = both(ir, module, func);
            let label = format!("{tag} {module}::{func}");
            let certs = certs_for(&f, &l, &label);
            assert_eq!(certs.len(), 11);
            for (kind, cert) in certs {
                let v = prove(&s, &cert).unwrap_or_else(|e| panic!("{label} {kind}: {e}"));
                assert!(
                    matches!(v.outcome, Outcome::Proved),
                    "{label} {kind}: {:?}",
                    v.outcome
                );
                println!(
                    "PROVED {label} {kind} ({:?}, {} lemmas): {:.3} s, rlimit {}",
                    cert.claim,
                    cert.lemmas.len(),
                    v.secs,
                    v.rlimit
                );
                proved += 1;
            }
        }
    }
    assert_eq!(proved, 44, "expected 44/44 production certificates proved");

    let ir0 = whole_dbg0();
    let muts = round_sat_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    let mut refuted = 0usize;
    for m in &muts {
        let (sym, f_orig, _) = both(ir0, m.module, m.func);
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

    let (_, _, l_fir) = both(ir0, "fir", "round_sat_q15");
    let c_fir = l_fir.checked().expect("checked");
    let mut bad_p = recant_backend::compile(&c_fir).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_p);
    let err = sim_backend::backend(&c_fir, &bad_p, "mutated-pisa")
        .expect_err(&format!("PISA-T mutant ({desc}) must fail backend-sim"));
    assert!(!err.to_string().is_empty(), "non-empty refusal for {desc}");
    println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {err}");
    println!("TOTAL_Z3_SECS: {:.2}", t0.elapsed().as_secs_f64());
}
