//! Independent checker (`recant_smt`) tests and live Z3 proofs for untouched
//! production `recant_workloads::deflate::dist_index` (#1324).

#[path = "../../../recant-lift/tests/support/deflate_dist_ir.rs"]
pub(crate) mod deflate_dist_ir;

pub(crate) use crate::key_gen::key_gen_ir;
use crate::support::z3;
use crate::target32_phi::deflate32;
use recant_backend::compile_mem;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_load, lift_mem, lift_struct, sim_lift, solver};

fn ir_whole() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str) -> (Func, Lifted) {
    let sym = deflate_dist_ir::symbol(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

fn twice<E: std::fmt::Display>(
    make: impl Fn() -> Result<Certificate, E>,
    kind: &str,
) -> Certificate {
    let c = make().unwrap_or_else(|e| panic!("{kind}: {e}"));
    same_cert(&c, &make().unwrap_or_else(|e| panic!("{kind} again: {e}")));
    c
}

fn certs(f: &Func, l: &Lifted, name: &str) -> Vec<(&'static str, Certificate)> {
    let c_lift = l.checked().expect("checked");
    let w = l
        .memory
        .as_ref()
        .expect("DIST_BASE constant table in memory");
    let c_mem = wf::check(&w.module).expect("wrapped checked");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");

    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&c_mem, &p, back).expect("fallbacks"),
            Fallbacks::default(),
            "{name}: zero backend fallbacks (backward {back})"
        );
    }

    vec![
        (
            "lift",
            twice(|| cert_lift::lift(f, &c_lift, &Io::of(l), name), "lift"),
        ),
        (
            "lift-mem",
            twice(|| lift_mem::wrapper(f, l, name), "lift-mem"),
        ),
        (
            "lift-struct",
            twice(|| lift_struct::certificate(f, l, name), "lift-struct"),
        ),
        ("lift-sim", twice(|| sim_lift::lift(f, l, name), "lift-sim")),
        (
            "backend",
            twice(|| backend_cert::backend(&c_mem, &p, name), "backend"),
        ),
        (
            "backend-sim",
            twice(|| sim_backend::backend(&c_mem, &p, name), "backend-sim"),
        ),
        (
            "backend-back",
            twice(|| backend_cert::backend_back(&p, name), "backend-back"),
        ),
        (
            "backend-back-sim",
            twice(
                || sim_backend::backend_back(&c_mem, &p, &format!("{name} back")),
                "backend-back-sim",
            ),
        ),
    ]
}

#[test]
fn deflate_dist_index_reads_builds_certs_and_refuses_near_misses() {
    for (tag, ir) in [
        ("whole-crate dbg=0", ir_whole()),
        ("deflate-crate dbg=0", deflate32()),
    ] {
        let (f, l) = both(ir);
        assert_eq!(f.rets, [32, 32], "{tag}");
        let cs = certs(&f, &l, &format!("deflate::dist_index ({tag})"));
        assert_eq!(cs.len(), 8, "{tag}");
        let (_, ls) = cs
            .iter()
            .find(|(k, _)| *k == "lift-struct")
            .expect("lift-struct");
        assert!(
            ls.lemmas.iter().any(|c| c.name.contains("load bound")),
            "{tag}: missing load bound lemma"
        );
    }

    let ir = ir_whole();
    for nm in deflate_dist_ir::near_misses(ir) {
        let sym = deflate_dist_ir::symbol(&nm.ir);
        match nm.checker {
            Some(want) => match llvm_ir::read(&nm.ir, &sym) {
                Ok(_) => panic!("near miss `{}` unexpectedly read by checker", nm.what),
                Err(e) => assert!(
                    e.contains(want),
                    "near miss `{}`: expected `{want}` in `{e}`",
                    nm.what
                ),
            },
            None => {
                let f = llvm_ir::read(&nm.ir, &sym)
                    .unwrap_or_else(|e| panic!("OOB near miss `{}` should read: {e}", nm.what));
                let load = f
                    .blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .find(|i| matches!(i.kind, llvm_ir::Kind::Load { .. }))
                    .expect("load instruction");
                let lemmas = lift_load::lemmas(&f, load).expect("load lemmas build");
                assert!(
                    lemmas.iter().any(|c| c.name.contains("load bound")),
                    "OOB near miss `{}` missing load bound lemma",
                    nm.what
                );
            }
        }
    }

    let no_sw = concat!(
        "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\n",
        "define dso_local i32 @no_switch_sw_name(i32 noundef %0) {\n",
        "start:\n",
        "  %sw.0.0 = add i32 %0, 1\n",
        "  ret i32 %sw.0.0\n",
        "}\n",
    );
    llvm_ir::read(no_sw, "no_switch_sw_name")
        .expect("llvm_switch must stay inactive on non-switch functions");
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): deflate::dist_index full certificate proofs and mutant refutations"]
fn deflate_dist_index_proves_and_mutants_refute_with_z3() {
    let solver = z3();
    let cache = Cache::standard();
    let start = std::time::Instant::now();

    let mut proved = 0usize;
    for (tag, ir) in [
        ("whole-crate dbg=0", ir_whole()),
        ("deflate-crate dbg=0", deflate32()),
    ] {
        let (f, l) = both(ir);
        for (kind, cert) in certs(&f, &l, &format!("deflate::dist_index ({tag})")) {
            let v = cert::prove_in(&solver, &cache, &cert, solver::ATTEMPT_RLIMIT)
                .unwrap_or_else(|e| panic!("{tag} {kind}: {e}"));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{tag} {kind}: {:?}",
                v.outcome
            );
            println!(
                "deflate::dist_index ({tag}) {kind}: Proved in {:.3} s, rlimit {}",
                v.secs, v.rlimit
            );
            proved += 1;
        }
    }
    assert_eq!(proved, 16);

    let ir = ir_whole();
    let (_, l0) = both(ir);
    let c0 = l0.checked().expect("checked");

    for nm in deflate_dist_ir::near_misses(ir)
        .into_iter()
        .filter(|nm| nm.checker.is_none())
    {
        let sym = deflate_dist_ir::symbol(&nm.ir);
        let f = llvm_ir::read(&nm.ir, &sym).expect("OOB near miss reads");
        let load = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|i| matches!(i.kind, llvm_ir::Kind::Load { .. }))
            .expect("load instruction");
        let cert = lift_load::lemmas(&f, load)
            .expect("load lemmas build")
            .into_iter()
            .find(|c| c.name.contains("load bound"))
            .expect("load bound lemma");
        let v =
            cert::prove_in(&solver, &cache, &cert, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "deflate::dist_index OOB near miss `{}`: {:?} in {:.3} s",
            nm.what, v.outcome, v.secs
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "OOB near miss `{}` must refute: {:?}",
            nm.what,
            v.outcome
        );
    }

    for m in deflate_dist_ir::mutants(ir) {
        let sym = deflate_dist_ir::symbol(&m.ir);
        let f_bad = llvm_ir::read(&m.ir, &sym).expect("semantic mutant reads");
        for (kind, cert) in [
            (
                "lift",
                cert_lift::lift(&f_bad, &c0, &Io::of(&l0), m.what).expect("lift builds"),
            ),
            (
                "lift-sim",
                sim_lift::lift(&f_bad, &l0, m.what).expect("lift-sim builds"),
            ),
        ] {
            let v = cert::prove_in(&solver, &cache, &cert, solver::ATTEMPT_RLIMIT)
                .expect("solver runs");
            println!(
                "deflate::dist_index mutant `{}` ({kind}): {} in {:.3} s",
                m.what,
                if matches!(v.outcome, Outcome::Refuted(_)) {
                    "Refuted"
                } else {
                    "Unexpected"
                },
                v.secs
            );
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "mutant `{}` ({kind}) must refute: {:?}",
                m.what,
                v.outcome
            );
        }
    }

    let w = l0.memory.as_ref().expect("memory wrapper");
    let c_mem = wf::check(&w.module).expect("checked wrapper");
    let mut bad_pisa = compile_mem(&c_mem, w.msize()).expect("compiles");
    let mut mutated = false;
    for word in &mut bad_pisa.program.machine.prog {
        match recant_emu::encoding::decode(*word) {
            recant_emu::isa::Instr::Addi { d, imm } if imm != 0 => {
                *word = recant_emu::encoding::encode(recant_emu::isa::Instr::Addi {
                    d,
                    imm: imm.wrapping_add(1),
                });
                mutated = true;
                break;
            }
            recant_emu::isa::Instr::Xori { d, imm } if imm != 0 => {
                *word =
                    recant_emu::encoding::encode(recant_emu::isa::Instr::Xori { d, imm: imm ^ 1 });
                mutated = true;
                break;
            }
            _ => {}
        }
    }
    assert!(mutated, "mutated one PISA-T immediate instruction");
    let err = sim_backend::backend(&c_mem, &bad_pisa, "deflate::dist_index bad pisa")
        .expect_err("backend-sim must refuse corrupted PISA-T instruction");
    println!("deflate::dist_index bad PISA-T backend-sim: refused ({err})");
    println!(
        "deflate::dist_index: all {proved} production certificates proved and all OOB/semantic/PISA-T mutants refuted in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}
