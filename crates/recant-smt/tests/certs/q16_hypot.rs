//! Production `recant_workloads::q16::{add,sub,narrow,mul}` and
//! `recant_workloads::cordic::hypot` (#1193) in the independent checker
//! (`recant_smt`). Tier 1 checks byte-for-byte reader parity on walked (`fixed`)
//! and lowered (`wide128_arith`) IR across whole-crate `debuginfo=0`,
//! standalone `debuginfo=2`, and every semantic IR mutant, refuses every sound
//! near miss by name in both readers, and deterministically builds all five
//! scalar certificates (`lift-struct`, `lift`, `lift-sim`, `backend-sim`,
//! `backend-back-sim`) with zero backend fallbacks. Tier 3 proves all 23
//! decidable certificates live on Z3 5.3.3 from a cold cache and refutes real
//! semantic IR mutants plus corrupted rule/wide128 lemmas live in Z3.

#[path = "../../../recant-lift/tests/support/q16_hypot_ir.rs"]
pub(crate) mod q16_hypot_ir;

use crate::aes_round_expand::{Cold, walked};
use crate::cordic::cordic_ir;
use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Arg, Func, Ins, Kind};
use recant_smt::llvm_wide128::Op as WideOp;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_rules, lift_struct, lift_wide128, sim_lift, solver};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    cordic_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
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
    assert!(l.memory.is_none(), "{name} is pure scalar");
    let checked = l.checked().expect("checked R-MIR");
    let pisa = recant_backend::compile(&checked).expect("compiles to PISA-T");
    assert_eq!(
        sim_backend::fallbacks(&checked, &pisa, false).expect("forward fallbacks"),
        Fallbacks::default(),
        "{name}: zero forward backend fallbacks"
    );
    assert_eq!(
        sim_backend::fallbacks(&checked, &pisa, true).expect("backward fallbacks"),
        Fallbacks::default(),
        "{name}: zero backward backend fallbacks"
    );
    let lift_s = lift_struct::certificate(f, l, name).expect("lift-struct");
    same_cert(
        &lift_s,
        &lift_struct::certificate(f, l, name).expect("again"),
    );
    let lift_w = cert_lift::lift(f, &checked, &Io::of(l), name).expect("lift");
    same_cert(
        &lift_w,
        &cert_lift::lift(f, &checked, &Io::of(l), name).expect("again"),
    );
    let lift_sim_c = sim_lift::lift(f, l, name).expect("lift-sim");
    same_cert(&lift_sim_c, &sim_lift::lift(f, l, name).expect("again"));
    let be_fwd = sim_backend::backend(&checked, &pisa, name).expect("backend-sim");
    same_cert(
        &be_fwd,
        &sim_backend::backend(&checked, &pisa, name).expect("again"),
    );
    let be_bwd = sim_backend::backend_back(&checked, &pisa, name).expect("backend-back-sim");
    same_cert(
        &be_bwd,
        &sim_backend::backend_back(&checked, &pisa, name).expect("again"),
    );
    vec![
        ("lift-struct", lift_s),
        ("lift", lift_w),
        ("lift-sim", lift_sim_c),
        ("backend-sim", be_fwd),
        ("backend-back-sim", be_bwd),
    ]
}

#[test]
fn q16_and_hypot_readers_agree_refuse_near_misses_and_build_certificates() {
    let ir = ir();
    let ir_dbg = dbg2_ir();

    let targets = [
        (
            "q16::add",
            q16_hypot_ir::q16_add(ir),
            q16_hypot_ir::q16_add(ir_dbg),
            false,
        ),
        (
            "q16::sub",
            q16_hypot_ir::q16_sub(ir),
            q16_hypot_ir::q16_sub(ir_dbg),
            false,
        ),
        (
            "q16::narrow",
            q16_hypot_ir::q16_narrow(ir),
            q16_hypot_ir::q16_narrow(ir_dbg),
            true,
        ),
        (
            "q16::mul",
            q16_hypot_ir::q16_mul(ir),
            q16_hypot_ir::q16_mul(ir_dbg),
            true,
        ),
        (
            "cordic::hypot",
            q16_hypot_ir::cordic_hypot(ir),
            q16_hypot_ir::cordic_hypot(ir_dbg),
            true,
        ),
    ];

    for (label, sym, sym_dbg, has_i128) in targets {
        let w = walked(ir, &sym);
        let w_dbg = walked(ir_dbg, &sym_dbg);
        assert_eq!(w_dbg.len(), w.len(), "{label}: dbg0 vs dbg2 walked length");
        if has_i128 {
            let low = lowered(ir, &sym);
            let low_dbg = lowered(ir_dbg, &sym_dbg);
            assert_eq!(
                low_dbg.len(),
                low.len(),
                "{label}: dbg0 vs dbg2 lowered length"
            );
            assert!(
                !low.iter().any(|(_, l)| l.contains("i128")),
                "{label}: zero i128 lines left after lowering"
            );
        }
        let (f, l) = both(ir, &sym);
        assert_eq!(f.rets, [8, 8, 32], "{label}: Result<i32, Q16Error> layout");
        let certs = certificates(&f, &l, label);
        assert_eq!(certs.len(), 5);
    }

    // Byte-for-byte reader parity on every semantic IR mutant.
    for m in q16_hypot_ir::mutants(ir) {
        let _ = walked(&m.ir, &m.sym);
        if matches!(m.fn_name, "q16::narrow" | "q16::mul" | "cordic::hypot") {
            let _ = lowered(&m.ir, &m.sym);
        }
    }

    // Every near miss refused by name in BOTH readers.
    for m in q16_hypot_ir::near_misses(ir) {
        let lifter = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(lifter.contains(&m.names), "lifter, {}: {lifter}", m.what);
        let checker = llvm_ir::read(&m.ir, &m.read).expect_err(m.what);
        assert!(checker.contains(&m.names), "checker, {}: {checker}", m.what);
    }
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16::{add,sub,narrow,mul} and cordic::hypot certificates"]
fn q16_and_hypot_certificates_prove_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("q16-hypot-z3-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let ir = ir();
    let start = std::time::Instant::now();
    let mut proved = 0usize;

    let full_targets = [
        ("q16::add", q16_hypot_ir::q16_add(ir), true),
        ("q16::sub", q16_hypot_ir::q16_sub(ir), true),
        ("q16::narrow", q16_hypot_ir::q16_narrow(ir), true),
        ("q16::mul", q16_hypot_ir::q16_mul(ir), true),
        ("cordic::hypot", q16_hypot_ir::cordic_hypot(ir), false),
    ];

    for (name, sym, all_five) in full_targets {
        let (f, l) = both(ir, &sym);
        let certs: Vec<_> = certificates(&f, &l, name)
            .into_iter()
            .filter(|(kind, _)| {
                all_five || matches!(*kind, "lift-struct" | "backend-sim" | "backend-back-sim")
            })
            .collect();
        let verdicts = recant_smt::cert_par::each(&certs, |(kind, c)| {
            let v = if *kind == "lift-sim" && name == "q16::mul" {
                recant_smt::cert_split::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT)
                    .expect("solver runs")
            } else {
                cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs")
            };
            println!(
                "{name} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                c.query.len(),
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            (*kind, v.outcome)
        });
        for (kind, outcome) in verdicts {
            assert!(
                matches!(outcome, Outcome::Proved),
                "{name} {kind}: {outcome:?}"
            );
            proved += 1;
        }
    }
    assert_eq!(proved, 23, "20 q16 + 3 cordic::hypot certificates");
    println!(
        "q16::{{add,sub,narrow,mul}} + cordic::hypot: all {proved} production certificates proved in {:.2} s",
        start.elapsed().as_secs_f64()
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): q16 and hypot mutant refutation"]
fn q16_and_hypot_mutants_refute_with_z3() {
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("q16-hypot-mutants-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let solver = z3();
    let ir = ir();

    let (_, l_add) = both(ir, &q16_hypot_ir::q16_add(ir));
    let (_, l_sub) = both(ir, &q16_hypot_ir::q16_sub(ir));
    let (_, l_narrow) = both(ir, &q16_hypot_ir::q16_narrow(ir));
    let (f_mul, l_mul) = both(ir, &q16_hypot_ir::q16_mul(ir));
    let (_, l_hypot) = both(ir, &q16_hypot_ir::cordic_hypot(ir));

    // 1. Structural refusal of all 7 real semantic IR mutants against real lifted R-MIR,
    //    plus whole-run Z3 refutation of the swapped-discriminant sret mutant on q16::add.
    for m in q16_hypot_ir::mutants(ir) {
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        let real_l = match m.fn_name {
            "q16::add" => &l_add,
            "q16::sub" => &l_sub,
            "q16::narrow" => &l_narrow,
            "q16::mul" => &l_mul,
            "cordic::hypot" => &l_hypot,
            other => panic!("unexpected {other}"),
        };
        let err = lift_struct::certificate(&f_bad, real_l, m.what)
            .expect_err(&format!("lift-struct must refuse `{}`", m.what));
        println!("semantic mutant `{}`: lift-struct refused ({err})", m.what);

        if m.what.contains("swaps Ok/Err") {
            let checked = real_l.checked().expect("checked");
            let c = cert_lift::lift(&f_bad, &checked, &Io::of(real_l), m.what)
                .expect("whole-run lift cert builds");
            let v =
                cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
            println!(
                "live Z3 sret tag-swap mutant: {:?} in {:.3} s, rlimit {}",
                v.outcome, v.secs, v.rlimit
            );
            assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
        }
    }

    // 2. Live Z3 refutation of swapped sadd.overflow / ssub.overflow lift rules.
    let sadd_ins = Ins {
        name: Some("ovf".into()),
        width: 1,
        kind: Kind::Intrinsic(
            "sadd.overflow".into(),
            vec![
                (Arg::Local("a".into()), None),
                (Arg::Local("b".into()), None),
            ],
        ),
    };
    let ssub_ins = Ins {
        name: Some("ovf".into()),
        width: 1,
        kind: Kind::Intrinsic(
            "ssub.overflow".into(),
            vec![
                (Arg::Local("a".into()), None),
                (Arg::Local("b".into()), None),
            ],
        ),
    };
    let m_sadd = lift_rules::matched(&sadd_ins).expect("sadd rule");
    let m_ssub = lift_rules::matched(&ssub_ins).expect("ssub rule");
    for (label, ins, wrong_match) in [
        ("sadd.overflow with ssub template", &sadd_ins, &m_ssub),
        ("ssub.overflow with sadd template", &ssub_ins, &m_sadd),
    ] {
        let c = lift_rules::lemma(ins, wrong_match).expect("corrupted overflow rule lemma");
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{label}: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{label}: {:?}",
            v.outcome
        );
    }

    // 3. Live Z3 refutation of every newly added wide128 group rule on q16::mul.
    let mut bad_sext32 = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::Sext32))
        .expect("sext32 group")
        .clone();
    bad_sext32.words[1].off = 0;

    let mut bad_mul_pair = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::MulPair(_)))
        .expect("mul_pair group")
        .clone();
    bad_mul_pair.words[0].c = 1; // wrong rhs word index

    let mut bad_ashr = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::Ashr(_)))
        .expect("ashr group")
        .clone();
    bad_ashr.words[3].off = 15; // wrong top-word shift

    let mut bad_add_const = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::AddConst(_)))
        .expect("add_const group")
        .clone();
    bad_add_const.words[0].c ^= 1;

    let mut bad_icmp_ult = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::IcmpUlt(_)))
        .expect("icmp_ult group")
        .clone();
    bad_icmp_ult.words[1].c ^= 1;

    let mut bad_trunc32 = f_mul
        .wide
        .iter()
        .find(|g| matches!(g.op, WideOp::Trunc32))
        .expect("trunc32 group")
        .clone();
    bad_trunc32.words[0].from = format!("{}.w1", bad_trunc32.operand);

    for (tag, bad_g) in [
        ("bad wide128 sext32", bad_sext32),
        ("bad wide128 mul_pair", bad_mul_pair),
        ("bad wide128 ashr", bad_ashr),
        ("bad wide128 add_const", bad_add_const),
        ("bad wide128 icmp_ult", bad_icmp_ult),
        ("bad wide128 trunc32", bad_trunc32),
    ] {
        let c = lift_wide128::lemma(&bad_g).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let v = cert::prove_in(&solver, &cache, &c, solver::ATTEMPT_RLIMIT).expect("solver runs");
        println!(
            "{tag}: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: {:?}",
            v.outcome
        );
    }
}
