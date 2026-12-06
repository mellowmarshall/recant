//! Independent checker (`recant_smt`) tests and live Z3 proofs for untouched
//! production `recant_workloads::fft::twiddle_q15` (#1308).

#[path = "../../../recant-lift/tests/support/fft_twiddle_ir.rs"]
pub(crate) mod fft_twiddle_ir;

pub(crate) use crate::key_gen::key_gen_ir;
pub(crate) use crate::support::pid_fft_ir;
use crate::support::z3;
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

fn ir_standalone(dbg: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match dbg {
        0 => &IR0,
        _ => &IR2,
    };
    slot.get_or_init(|| {
        fft_twiddle_ir::standalone(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), dbg)
    })
}

fn ir_whole() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str) -> (Func, Lifted) {
    let sym = fft_twiddle_ir::symbol(ir);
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
    let w = l.memory.as_ref().expect("constant table in data memory");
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
fn fft_twiddle_q15_reads_builds_certs_and_refuses_near_misses() {
    for (tag, ir) in [
        ("standalone dbg=0", ir_standalone(0)),
        ("standalone dbg=2", ir_standalone(2)),
        ("whole-crate dbg=0", ir_whole()),
    ] {
        let (f, l) = both(ir);
        assert_eq!(f.rets, [16, 16], "{tag}");
        let cs = certs(&f, &l, &format!("fft::twiddle_q15 ({tag})"));
        assert_eq!(cs.len(), 8, "{tag}");
        let (_, ls) = cs
            .iter()
            .find(|(k, _)| *k == "lift-struct")
            .expect("lift-struct");
        assert!(
            ls.lemmas
                .iter()
                .any(|c| c.name == "lift-rule cfg load bound"),
            "{tag}: missing cfg load bound lemma"
        );
    }

    let s0 = ir_standalone(0);
    for nm in fft_twiddle_ir::near_misses(s0) {
        let sym = fft_twiddle_ir::symbol(&nm.ir);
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
                let c = lift_load::lemmas(&f, load)
                    .expect("load lemmas build")
                    .into_iter()
                    .find(|c| c.name == "lift-rule cfg load bound")
                    .expect("cfg load bound");
                assert_eq!(c.name, "lift-rule cfg load bound", "{}", nm.what);
            }
        }
    }

    let pos_off = concat!(
        "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\n",
        "@T = private unnamed_addr constant [8 x i8] c\"\\01\\02\\03\\04\\05\\06\\07\\08\", align 2\n",
        "define dso_local i8 @hi_byte(i32 noundef %0) {\n",
        "start:\n",
        "  %m = and i32 %0, 3\n",
        "  %p = getelementptr inbounds nuw [2 x i8], ptr @T, i32 %m\n",
        "  %q = getelementptr inbounds nuw i8, ptr %p, i32 1\n",
        "  %v = load i8, ptr %q, align 1\n",
        "  ret i8 %v\n",
        "}\n",
    );
    let err = llvm_ir::read(pos_off, "hi_byte")
        .expect_err("stride-2 table read as i8 should reach base memory reader");
    assert!(
        !err.contains("misaligned constant byte offset"),
        "llvm_table_ptr must stay inactive on positive byte-offset GEP: {err}"
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): fft::twiddle_q15 full certificate proofs and mutant refutations"]
fn fft_twiddle_q15_proves_and_mutants_refute_with_z3() {
    let solver = z3();
    let cache = Cache::standard();
    let start = std::time::Instant::now();

    let mut proved = 0usize;
    for (tag, ir) in [
        ("standalone dbg=0", ir_standalone(0)),
        ("standalone dbg=2", ir_standalone(2)),
    ] {
        let (f, l) = both(ir);
        for (kind, cert) in certs(&f, &l, &format!("fft::twiddle_q15 ({tag})")) {
            let v = cert::prove_in(&solver, &cache, &cert, solver::ATTEMPT_RLIMIT)
                .unwrap_or_else(|e| panic!("{tag} {kind}: {e}"));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{tag} {kind}: {:?}",
                v.outcome
            );
            println!(
                "fft::twiddle_q15 ({tag}) {kind}: Proved in {:.3} s, rlimit {}",
                v.secs, v.rlimit
            );
            proved += 1;
        }
    }
    assert_eq!(proved, 16);

    let s0 = ir_standalone(0);
    let (_, l0) = both(s0);
    let c0 = l0.checked().expect("checked");

    // 1. Out-of-bounds real-IR near misses must refute `lift-rule cfg load bound`.
    for nm in fft_twiddle_ir::near_misses(s0)
        .into_iter()
        .filter(|nm| nm.checker.is_none())
    {
        let sym = fft_twiddle_ir::symbol(&nm.ir);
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
            .find(|c| c.name == "lift-rule cfg load bound")
            .expect("cfg load bound");
        let v =
            cert::prove_in(&solver, &cache, &cert, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "fft::twiddle_q15 OOB near miss `{}`: {:?} in {:.3} s",
            nm.what, v.outcome, v.secs
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "OOB near miss `{}` must refute: {:?}",
            nm.what,
            v.outcome
        );
    }

    // 2. Semantic IR mutants must refute whole-run equivalence (`lift` and `lift-sim`).
    for m in fft_twiddle_ir::mutants(s0) {
        let sym = fft_twiddle_ir::symbol(&m.ir);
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
                "fft::twiddle_q15 mutant `{}` ({kind}): {:?} in {:.3} s",
                m.what, v.outcome, v.secs
            );
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "mutant `{}` ({kind}) must refute: {:?}",
                m.what,
                v.outcome
            );
        }
    }

    // 3. Corrupted compiled PISA-T backend instruction must be refused by `backend-sim`.
    let w = l0.memory.as_ref().expect("memory wrapper");
    let c_mem = wf::check(&w.module).expect("checked wrapper");
    let mut bad_pisa = compile_mem(&c_mem, w.msize()).expect("compiles");
    let mut mutated = false;
    for word in &mut bad_pisa.program.machine.prog {
        if let recant_emu::isa::Instr::Addi { d, imm } = recant_emu::encoding::decode(*word)
            && imm != 0
        {
            *word = recant_emu::encoding::encode(recant_emu::isa::Instr::Addi {
                d,
                imm: imm.wrapping_add(1),
            });
            mutated = true;
            break;
        }
    }
    assert!(mutated, "mutated one PISA-T Addi instruction");
    let err = sim_backend::backend(&c_mem, &bad_pisa, "fft::twiddle_q15 bad pisa")
        .expect_err("backend-sim must refuse corrupted PISA-T instruction");
    println!("fft::twiddle_q15 bad PISA-T backend-sim: refused ({err})");
    println!(
        "fft::twiddle_q15: all {proved} production certificates proved and all OOB/semantic/PISA-T mutants refuted in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}
