//! Production `recant_workloads::qmatrix::Fmt::fit` and
//! `recant_workloads::ekf_q16::RangeBearingQ16::innovation` (#1329) in the
//! independent checker (`recant_smt`). Tier 1 verifies byte-for-byte lowered
//! parity (`wide128_arith::lowered`), reader agreement across whole-crate
//! `debuginfo=0` and `debuginfo=2`, refusal of every sound near miss by name in
//! both readers, and deterministic certificate generation with zero backend
//! fallbacks. Tier 3 proves all certificates live on Z3 5.3.3, refutes every
//! semantic IR mutant, refutes corrupted `lift-wide128` group lemmas, and
//! refutes a compiled PISA-T mutant.

#[path = "../../../recant-lift/tests/support/qmatrix_fit_ir.rs"]
pub(crate) mod qmatrix_fit_ir;

use crate::key_gen_ir;
use crate::support::z3;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{Group, Op};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_mem, lift_struct, lift_wide128, sim_lift, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    qmatrix_fit_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn lowered(ir: &str, sym: &str) -> Vec<(usize, String)> {
    let a = recant_lift::wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|(n, e)| panic!("lifter lowered ({sym}) line {n}: {e}"));
    let b = recant_smt::llvm_wide128_arith::lowered(ir, sym)
        .unwrap_or_else(|e| panic!("checker lowered ({sym}): {e}"));
    assert_eq!(a, b, "byte-for-byte wide128_arith::lowered parity ({sym})");
    a
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    for (x, y) in std::iter::once((a, b)).chain(a.lemmas.iter().zip(&b.lemmas)) {
        assert_eq!((&x.name, &x.query), (&y.name, &y.query));
    }
}

fn certificates(f: &Func, l: &Lifted, name: &str) -> Vec<(&'static str, Certificate)> {
    let checked = l.checked().expect("checked R-MIR");
    let (run, pisa) = match &l.memory {
        Some(w) => {
            let c = recant_mir::wf::check(&w.module).expect("wrapper checked");
            let p = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
            (c, p)
        }
        None => {
            let c = l.checked().expect("checked");
            let p = recant_backend::compile(&c).expect("compiles");
            (c, p)
        }
    };
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&run, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "{name}: zero backend fallbacks (backward: {back})"
        );
    }
    let build = |k: &str| match k {
        "lift-struct" => lift_struct::certificate(f, l, name).expect(k),
        "lift" => cert_lift::lift(f, &checked, &Io::of(l), name).expect(k),
        "lift-sim" => sim_lift::lift(f, l, name).expect(k),
        "lift-mem" => lift_mem::wrapper(f, l, name).expect(k),
        "backend-sim" => sim_backend::backend(&run, &pisa, name).expect(k),
        _ => sim_backend::backend_back(&run, &pisa, name).expect(k),
    };
    let mut kinds = vec!["lift-struct", "lift", "lift-sim"];
    if l.memory.is_some() {
        kinds.push("lift-mem");
    }
    kinds.extend(["backend-sim", "backend-back-sim"]);
    kinds
        .into_iter()
        .map(|k| {
            let c = build(k);
            same_cert(&c, &build(k));
            (k, c)
        })
        .collect()
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qmatrix_fit_readers_agree_refuse_near_misses_and_build_certificates() {
    let ir = ir();
    let sym_fit = qmatrix_fit_ir::fit(ir);
    let low = lowered(ir, &sym_fit);
    assert!(
        !low.iter().any(|(_, l)| l.contains("i128")),
        "no i128 line left after lowering"
    );
    let code = |ls: &[(usize, String)]| {
        ls.iter()
            .filter(|(_, l)| !l.trim_start().starts_with("#dbg_"))
            .count()
    };
    let other = dbg2_ir();
    assert_eq!(
        code(&lowered(other, &qmatrix_fit_ir::fit(other))),
        code(&low),
        "Fmt::fit whole dbg2"
    );

    let (f_fit, l_fit) = both(ir, &sym_fit);
    assert_eq!(f_fit.rets, [8, 8, 32, 32], "Result<i64, Q16Error> layout");
    let ops: Vec<&Op> = f_fit.wide.iter().map(|g| &g.op).collect();
    for (kind, has) in [
        ("param", ops.iter().any(|o| matches!(o, Op::Param))),
        ("select", ops.iter().any(|o| matches!(o, Op::Select(..)))),
        ("add", ops.iter().any(|o| matches!(o, Op::Add(_)))),
        (
            "icmp ult",
            ops.iter()
                .any(|o| matches!(o, Op::Icmp(p, _) if p == "ult")),
        ),
        ("trunc", ops.iter().any(|o| matches!(o, Op::Trunc))),
    ] {
        assert!(has, "Fmt::fit keeps a {kind} group");
    }
    assert_eq!(certificates(&f_fit, &l_fit, "qmatrix::Fmt::fit").len(), 5);

    let (f_innov, l_innov) = both(ir, &qmatrix_fit_ir::innovation(ir));
    assert_eq!(
        f_innov.rets,
        [8, 8, 32, 32],
        "Result<[i32; 2], Q16Error> layout"
    );
    assert_eq!(
        certificates(&f_innov, &l_innov, "ekf_q16::RangeBearingQ16::innovation").len(),
        6
    );

    let (f, l) = both(other, &qmatrix_fit_ir::fit(other));
    assert_eq!(certificates(&f, &l, "qmatrix::Fmt::fit").len(), 5);
    let (f, l) = both(other, &qmatrix_fit_ir::innovation(other));
    assert_eq!(
        certificates(&f, &l, "ekf_q16::RangeBearingQ16::innovation").len(),
        6
    );

    for m in qmatrix_fit_ir::mutants(ir) {
        if m.target == "qmatrix::Fmt::fit" {
            let _ = lowered(&m.ir, &m.sym);
        }
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let real_l = match m.target {
            "qmatrix::Fmt::fit" => &l_fit,
            "ekf_q16::RangeBearingQ16::innovation" => &l_innov,
            other => panic!("unexpected {other}"),
        };
        assert!(
            lift_struct::certificate(&f_bad, real_l, m.what).is_err(),
            "lift-struct must refuse mutant `{}`",
            m.what
        );
    }

    let near = qmatrix_fit_ir::near_misses(ir);
    assert_eq!(near.len(), 16);
    for nm in near {
        let lifter = recant_lift::lift(&nm.ir, &nm.read)
            .expect_err(nm.what)
            .to_string();
        assert!(lifter.contains(&nm.names), "lifter, {}: {lifter}", nm.what);
        let checker = llvm_ir::read(&nm.ir, &nm.read).expect_err(nm.what);
        let want_checker = nm.checker_names.unwrap_or(&nm.names);
        assert!(
            checker.contains(want_checker),
            "checker, {}: {checker}",
            nm.what
        );
        if let Some((_, want_checker)) = nm.two64 {
            let e2 = recant_smt::llvm_two64::read(&nm.ir, &nm.read).expect_err(nm.what);
            assert!(e2.contains(want_checker), "llvm_two64, {}: {e2}", nm.what);
        }
        if let Some(msg) = nm.wide_two {
            let g = llvm_ir::gate(&nm.ir).expect("gates");
            let w2 =
                recant_smt::llvm_wide128_two::read_gated(&g, &nm.read, &[]).expect_err(nm.what);
            assert!(w2.contains(msg), "wide128_two, {}: {w2}", nm.what);
        }
    }
}

fn bad_group(
    f: &Func,
    what: &str,
    pick: impl Fn(&Group) -> bool,
    change: impl Fn(&mut Group),
) -> (String, Group) {
    let mut g = f
        .wide
        .iter()
        .find(|g| pick(g))
        .unwrap_or_else(|| panic!("{what}"))
        .clone();
    change(&mut g);
    (what.to_string(), g)
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_qmatrix_fit_proves_and_mutants_refute_with_z3() {
    let cache = Cache::standard();
    let solver = z3();
    let ir = ir();
    let ir_dbg2 = dbg2_ir();
    let start = std::time::Instant::now();

    let targets = [
        ("Fmt::fit (whole, dbg0)", ir, qmatrix_fit_ir::fit(ir), true),
        (
            "Fmt::fit (whole, dbg2)",
            ir_dbg2,
            qmatrix_fit_ir::fit(ir_dbg2),
            true,
        ),
        (
            "RangeBearingQ16::innovation (whole, dbg0)",
            ir,
            qmatrix_fit_ir::innovation(ir),
            false,
        ),
        (
            "RangeBearingQ16::innovation (whole, dbg2)",
            ir_dbg2,
            qmatrix_fit_ir::innovation(ir_dbg2),
            false,
        ),
    ];

    let mut proved = 0usize;
    for (label, text, sym, whole_run) in targets {
        let (f, l) = both(text, &sym);
        let certs: Vec<_> = certificates(&f, &l, label)
            .into_iter()
            .filter(|(kind, _)| whole_run || !matches!(*kind, "lift" | "lift-sim"))
            .collect();
        for (kind, c) in certs {
            let v =
                cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
            println!(
                "{label} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                c.query.len(),
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "{label} {kind}");
            proved += 1;
        }
    }
    assert_eq!(
        proved, 18,
        "2 Fmt::fit targets x 5 + 2 innovation targets x 4"
    );

    // Semantic IR mutants: live Z3 whole-run lift + lift-sim refutation.
    let (f_fit, l_fit) = both(ir, &qmatrix_fit_ir::fit(ir));
    let (_, l_innov) = both(ir, &qmatrix_fit_ir::innovation(ir));
    for m in qmatrix_fit_ir::mutants(ir) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let real_l = match m.target {
            "qmatrix::Fmt::fit" => &l_fit,
            "ekf_q16::RangeBearingQ16::innovation" => &l_innov,
            other => panic!("unexpected {other}"),
        };
        let err = lift_struct::certificate(&f_bad, real_l, m.what)
            .expect_err("lift-struct refuses mutant");
        println!("mutant `{}`: lift-struct refused ({err})", m.what);
        let checked = real_l.checked().expect("checked");
        let c_lift = cert_lift::lift(&f_bad, &checked, &Io::of(real_l), m.what).expect("lift cert");
        let v_lift =
            cert::prove_in(&solver, &cache, &c_lift, solver::ATTEMPT_RLIMIT).expect("solver runs");
        let c_sim = sim_lift::lift(&f_bad, real_l, m.what).expect("lift-sim cert");
        let v_sim =
            cert::prove_in(&solver, &cache, &c_sim, solver::ATTEMPT_RLIMIT).expect("solver runs");
        let tag = |o: &Outcome| match o {
            Outcome::Refuted(_) => "Refuted",
            Outcome::Proved => "Proved",
            Outcome::Vacuous => "Vacuous",
            Outcome::Unknown(_) => "Unknown",
        };
        println!(
            "mutant `{}`: lift {} ({:.3} s, rlimit {}) / lift-sim {} ({:.3} s, rlimit {})",
            m.what,
            tag(&v_lift.outcome),
            v_lift.secs,
            v_lift.rlimit,
            tag(&v_sim.outcome),
            v_sim.secs,
            v_sim.rlimit
        );
        assert!(matches!(v_lift.outcome, Outcome::Refuted(_)));
        assert!(matches!(v_sim.outcome, Outcome::Refuted(_)));
    }

    // Corrupted lift-wide128 group lemmas on Fmt::fit.
    let bad_groups = [
        bad_group(
            &f_fit,
            "param: swap w0 and w1",
            |g| matches!(g.op, Op::Param),
            |g| g.words.swap(0, 1),
        ),
        bad_group(
            &f_fit,
            "select: flip bias low word",
            |g| matches!(g.op, Op::Select(..)),
            |g| g.words[0].off ^= 1,
        ),
        bad_group(
            &f_fit,
            "add: drop word 1 carry",
            |g| matches!(g.op, Op::Add(_)),
            |g| g.words[1].c = 0,
        ),
        bad_group(
            &f_fit,
            "icmp ult: compare wrong word 3",
            |g| matches!(&g.op, Op::Icmp(p, _) if p == "ult"),
            |g| g.words[3].from = format!("{}.w2", g.operand),
        ),
        bad_group(
            &f_fit,
            "trunc: read hi from w2 instead of w1",
            |g| matches!(g.op, Op::Trunc),
            |g| g.words[1].from = format!("{}.w2", g.operand),
        ),
    ];
    for (what, g) in bad_groups {
        let c = lift_wide128::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "bad group `{what}`: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }

    // Compiled PISA-T mutant on Fmt::fit.
    let checked = l_fit.checked().expect("checked");
    let mut bad_pisa = recant_backend::compile(&checked).expect("compiles");
    let mut mutated = None;
    for word in &mut bad_pisa.program.machine.prog {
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
            _ => {}
        }
    }
    let what = mutated.expect("found a PISA-T immediate instruction to mutate");
    let err = sim_backend::backend(&checked, &bad_pisa, "bad PISA-T")
        .expect_err("backend-sim must refuse corrupted PISA-T instruction");
    println!("PISA-T mutant ({what}): backend-sim refused ({err})");

    println!(
        "qmatrix::Fmt::fit + RangeBearingQ16::innovation: {proved}/18 proved + 5/5 mutants + 5/5 bad groups + PISA-T mutant in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}
