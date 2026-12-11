//! Production `recant_workloads::q16::round_div` (#1730) in the independent
//! checker (`recant-smt`):
//! - Tier 1: byte-for-byte `wide128_arith::lowered` parity (`dbg0`, `dbg2`,
//!   standalone `q16.rs`), `rets == [8, 8, 32, 32, 32, 32]`, all new `Op`
//!   groups (`SdivGen`, `Abs`, `Freeze`, `Select(Undef)`), `rmir_wide` summary,
//!   deterministic 5 certificates with zero forward & backward fallbacks, all
//!   28 dual-reader near misses refused in BOTH readers, and all 7 semantic IR
//!   mutants refused by `lift-struct`.
//! - Tier 3 (live Z3 5.3.3, cold `TempCache`): `lift_wide128_div4_plan` general
//!   lemmas + `pin(2)`, all 5 top-level certificates (`lift-struct`, `lift`,
//!   `lift-sim`, `backend-sim`, `backend-back-sim`) on `dbg0` and `dbg2`, live
//!   Z3 refutation of all 7 semantic IR mutants (`lift-struct` refused + `lift`
//!   and `lift-sim` refuted), 4+ broken `lift-wide128` group lemmas (`SdivGen`,
//!   `Abs`, `Freeze`, `Select(Undef)`), and a compiled PISA-T mutant.

use crate::q16_round_div_ir;
use crate::q16_round_div_near;
use crate::support::z3;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{Group, Op, Wide};
use recant_smt::rmir_div::Chains;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_struct, lift_wide128, lift_wide128_div4_plan, sim_lift, solver};
use std::path::{Path, PathBuf};
use std::time::Instant;

struct TempCache(PathBuf);

impl TempCache {
    fn new(tag: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cold-cache-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create cold cache dir");
        Self(dir)
    }

    fn cache(&self) -> Cache {
        Cache::at(&self.0, &solver::pin())
    }

    fn count(&self) -> usize {
        std::fs::read_dir(&self.0)
            .map(|d| {
                d.filter_map(Result::ok)
                    .filter(|e| e.path().extension().is_some_and(|x| x == "smt2"))
                    .count()
            })
            .unwrap_or(0)
    }
}

impl Drop for TempCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn whole_dbg0() -> &'static str {
    q16_round_div_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    q16_round_div_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg0() -> &'static str {
    q16_round_div_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg2() -> &'static str {
    q16_round_div_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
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
    assert_eq!(a, b, "wide128_arith::lowered parity ({sym})");
    a
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    assert_eq!((&a.name, &a.query), (&b.name, &b.query));
    for (x, y) in a.lemmas.iter().zip(&b.lemmas) {
        same_cert(x, y);
    }
}

fn certificates(f: &Func, l: &Lifted, label: &str) -> Vec<(&'static str, Certificate)> {
    let checked = l.checked().expect("checked R-MIR");
    let pisa = recant_backend::compile(&checked).expect("compiles to PISA-T");
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&checked, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "{label}: zero backend fallbacks (back={back})"
        );
    }
    let bwd = sim_backend::backward_fallbacks(&checked, &pisa).expect("bwd fallbacks");
    assert_eq!(
        (bwd.spans, bwd.paths, bwd.links, bwd.transfers, bwd.exchs),
        (0, 0, 0, 0, 0),
        "{label}: zero backward fallbacks"
    );
    let build = |k: &str| match k {
        "lift-struct" => lift_struct::certificate(f, l, label).expect(k),
        "lift" => cert_lift::lift(f, &checked, &Io::of(l), label).expect(k),
        "lift-sim" => sim_lift::lift(f, l, label).expect(k),
        "backend-sim" => sim_backend::backend(&checked, &pisa, label).expect(k),
        _ => sim_backend::backend_back(&checked, &pisa, label).expect(k),
    };
    [
        "lift-struct",
        "lift",
        "lift-sim",
        "backend-sim",
        "backend-back-sim",
    ]
    .into_iter()
    .map(|k| {
        let c = build(k);
        same_cert(&c, &build(k));
        (k, c)
    })
    .collect()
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
fn q16_round_div_readers_agree_refuse_near_misses_and_build_certs() {
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let (sym0, sym2) = (
        q16_round_div_ir::round_div(ir0),
        q16_round_div_ir::round_div(ir2),
    );
    let low0 = lowered(ir0, &sym0);
    let low2 = lowered(ir2, &sym2);
    assert!(
        !low0.iter().any(|(_, l)| l.contains("i128")),
        "no i128 left"
    );
    let code = |ls: &[(usize, String)]| {
        ls.iter()
            .filter(|(_, l)| !l.trim_start().starts_with("#dbg_"))
            .count()
    };
    assert_eq!(code(&low0), code(&low2), "dbg0 == dbg2 code lines");
    for (tag, ir) in [
        ("standalone dbg0", standalone_dbg0()),
        ("standalone dbg2", standalone_dbg2()),
    ] {
        let sym = q16_round_div_ir::round_div(ir);
        assert_eq!(code(&lowered(ir, &sym)), code(&low0), "{tag} code lines");
    }

    for (tag, ir, sym) in [("dbg0", ir0, &sym0), ("dbg2", ir2, &sym2)] {
        let (f, l) = both(ir, sym);
        assert_eq!(f.params.len(), 8, "{tag}: two i128 params -> 8 i32 words");
        assert_eq!(
            f.rets,
            [8, 8, 32, 32, 32, 32],
            "{tag}: Result<i128, Q16Error> layout"
        );
        let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
        for (kind, has) in [
            ("sdiv4", ops.iter().any(|o| matches!(o, Op::SdivGen(_)))),
            ("abs", ops.iter().any(|o| matches!(o, Op::Abs))),
            ("freeze", ops.iter().any(|o| matches!(o, Op::Freeze))),
            (
                "select(undef)",
                ops.iter()
                    .any(|o| matches!(o, Op::Select(_, Wide::Undef, Wide::Local(_)))),
            ),
            ("mul_gen", ops.iter().any(|o| matches!(o, Op::MulGen(_)))),
            ("store", ops.iter().any(|o| matches!(o, Op::Store))),
        ] {
            assert!(has, "{tag}: missing {kind} group");
        }

        let d = Chains::of(&f, &l).expect("rmir_wide chains");
        let w = d.wide().expect("four-word groups");
        println!(
            "q16::round_div ({tag}): wide_walks={} wide_outputs={} vars={}",
            w.len(),
            w.outputs(),
            l.module.vars.len()
        );
        let certs = certificates(&f, &l, &format!("q16::round_div {tag}"));
        assert_eq!(certs.len(), 5);
        for (k, c) in &certs {
            println!(
                "q16::round_div ({tag}) {k}: query={} bytes, lemmas={}",
                c.query.len(),
                c.lemmas.len()
            );
        }
        assert!(certs[1].1.query.contains(recant_smt::rmir_wide::MARK));
        assert!(certs[2].1.query.contains(recant_smt::rmir_wide::MARK));
        for c in [&certs[0].1, &certs[1].1, &certs[2].1] {
            for req in [
                "lift-wide128 sdiv4",
                "lift-wide128 abs",
                "lift-wide128 freeze",
                "lift-wide128 select",
            ] {
                assert!(
                    c.lemmas.iter().any(|m| m.name == req),
                    "{tag} {}: missing {req}",
                    c.name
                );
            }
        }
    }

    let (_, l0) = both(ir0, &sym0);
    for m in q16_round_div_ir::mutants(ir0) {
        let _ = lowered(&m.ir, &m.sym);
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        assert!(lift_struct::certificate(&f_bad, &l0, m.what).is_err());
        assert!(Chains::of(&f_bad, &l0).is_none());
    }

    let misses = q16_round_div_near::near_misses(ir0);
    assert!(
        misses.len() >= 25,
        "expected >= 25 near misses, got {}",
        misses.len()
    );
    for nm in &misses {
        let lifter = match recant_lift::lift(&nm.ir, &nm.read) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("lifter unexpectedly accepted near miss `{}`", nm.what),
        };
        let checker = match llvm_ir::read(&nm.ir, &nm.read) {
            Err(e) => e,
            Ok(_) => panic!("checker unexpectedly accepted near miss `{}`", nm.what),
        };
        assert!(lifter.contains(&nm.lifter), "lifter {}: {lifter}", nm.what);
        assert!(
            checker.contains(&nm.checker),
            "checker {}: {checker}",
            nm.what
        );
    }
}

fn prove(cache: &Cache, c: &Certificate) -> Verdict {
    cert::prove_in(&z3(), cache, c, solver::ATTEMPT_RLIMIT).expect("solver runs")
}

fn assert_refuted(v: &Verdict, what: &str) {
    let Outcome::Refuted(cex) = &v.outcome else {
        panic!("{what} must refute, got {:?}", v.outcome);
    };
    let head: Vec<_> = cex.iter().take(6).collect();
    println!(
        "REFUTED {what}: {:.3} s, rlimit {}, cex {:?}",
        v.secs, v.rlimit, head
    );
}

fn bad_group(
    f: &Func,
    what: &'static str,
    pick: impl Fn(&Group) -> bool,
    edit: impl Fn(&mut Group),
) -> (&'static str, Group) {
    let mut g = f
        .wide
        .iter()
        .find(|g| pick(g))
        .unwrap_or_else(|| panic!("group for {what}"))
        .clone();
    edit(&mut g);
    (what, g)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn q16_round_div_proves_cold_and_refutes_mutants_with_z3() {
    let t0 = Instant::now();
    let tmp = TempCache::new("q16-round-div");
    assert_eq!(tmp.count(), 0, "cold cache starts empty");
    let cache = tmp.cache();
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let (sym0, sym2) = (
        q16_round_div_ir::round_div(ir0),
        q16_round_div_ir::round_div(ir2),
    );

    for c in lift_wide128_div4_plan::general_lemmas().expect("general plan lemmas") {
        let v = prove(&cache, &c);
        println!(
            "PROVED plan {} ({} bytes): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.query.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        assert_eq!(v.outcome, Outcome::Proved, "{}", c.name);
    }
    let pin2 = lift_wide128_div4_plan::pin(2);
    let vp = prove(&cache, &pin2);
    println!(
        "PROVED pin(2): {:?} in {:.3} s, rlimit {}",
        vp.outcome, vp.secs, vp.rlimit
    );
    assert_eq!(vp.outcome, Outcome::Proved, "pin(2)");

    let mut proved = 0usize;
    for (tag, ir, sym) in [("dbg0", ir0, &sym0), ("dbg2", ir2, &sym2)] {
        let (f, l) = both(ir, sym);
        for (kind, c) in certificates(&f, &l, &format!("q16::round_div {tag}")) {
            let v = prove(&cache, &c);
            println!(
                "PROVED {tag} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                c.query.len(),
                c.lemmas.len(),
                v.outcome,
                v.secs,
                v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "{tag} {kind}");
            proved += 1;
        }
    }
    assert_eq!(proved, 10);
    let after_proofs = tmp.count();
    assert!(after_proofs > 0, "cold cache populated");
    println!("COLD_CACHE_PROOFS: 0 -> {after_proofs}");

    let (f0, l0) = both(ir0, &sym0);
    for m in q16_round_div_ir::mutants(ir0) {
        let l_mut = recant_lift::lift(&m.ir, &m.sym).expect("mutant lifts");
        let err = lift_struct::certificate(&f0, &l_mut, m.what).unwrap_err();
        println!("REFUSED lift-struct mutant `{}`: {err}", m.what);
        let c_mut = l_mut.checked().expect("mutant checked");
        let d = Chains::of(&f0, &l0).expect("real lift groups");
        let lc =
            cert_lift::lift_with(&f0, &c_mut, &Io::of(&l_mut), m.what, Some(&d)).expect("lift");
        assert_refuted(&prove(&cache, &lc), &format!("mutant `{}` lift", m.what));
        let d = Chains::of(&f0, &l0).expect("real lift groups");
        let sc = sim_lift::lift_with(&f0, &l_mut, m.what, Some(&d)).expect("lift-sim");
        assert_refuted(
            &prove(&cache, &sc),
            &format!("mutant `{}` lift-sim", m.what),
        );
    }

    let bad_groups = [
        bad_group(
            &f0,
            "sdiv4: word 1 of |n| from word 2",
            |g| matches!(g.op, Op::SdivGen(_)),
            |g| g.words[1].from = format!("{}.w2", g.operand),
        ),
        bad_group(
            &f0,
            "sdiv4: divisor word 2 reads word 1",
            |g| matches!(g.op, Op::SdivGen(_)),
            |g| g.words[2].c = 1,
        ),
        bad_group(
            &f0,
            "abs: word 1 reads word 2",
            |g| matches!(g.op, Op::Abs),
            |g| g.words[1].from = format!("{}.w2", g.operand),
        ),
        bad_group(
            &f0,
            "freeze: word 0 reads word 1",
            |g| matches!(g.op, Op::Freeze),
            |g| g.words[0].from = format!("{}.w1", g.operand),
        ),
        bad_group(
            &f0,
            "select(undef): word 2 true-arm field corrupted to 1",
            |g| matches!(g.op, Op::Select(_, Wide::Undef, Wide::Local(_))),
            |g| g.words[2].off = 1,
        ),
    ];
    for (what, g) in bad_groups {
        let c = lift_wide128::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = prove(&cache, &c);
        println!(
            "REFUTED bad group `{what}`: {:?} in {:.3} s, rlimit {}",
            v.outcome, v.secs, v.rlimit
        );
        let refuted = match &v.outcome {
            Outcome::Refuted(_) => true,
            Outcome::Unknown(m) => m.starts_with("lemma lift-wide128 ") && m.contains(": Refuted("),
            _ => false,
        };
        assert!(refuted, "bad group `{what}`: {:?}", v.outcome);
    }

    let checked = l0.checked().expect("checked");
    let mut bad_pisa = recant_backend::compile(&checked).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_pisa);
    let err = sim_backend::backend(&checked, &bad_pisa, "q16::round_div pisa mutant")
        .expect_err("structural backend-sim must refuse mutated PISA-T");
    println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {err}");
    let bw = sim_backend::backend_words(&checked, &bad_pisa, "q16::round_div pisa mutant")
        .expect("backend_words builds");
    assert_refuted(
        &prove(&cache, &bw),
        &format!("PISA-T mutant ({desc}) backend-sim (words)"),
    );

    let total_entries = tmp.count();
    println!(
        "COLD_CACHE_TOTAL: 0 -> {total_entries}, TOTAL_Z3_SECS: {:.2}",
        t0.elapsed().as_secs_f64()
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn q16_round_div_fast_path_dirty_ancilla_inverse_mutant_refutes_with_z3() {
    use recant_ast::ast::UpdateOp;
    use recant_mir::ir::Instr as MirInstr;

    let tmp = TempCache::new("q16-fast-dirty-inv");
    let cache = tmp.cache();
    let ir0 = whole_dbg0();
    let sym0 = q16_round_div_ir::round_div(ir0);
    let (f0, l0) = both(ir0, &sym0);
    let base_checked = l0.checked().expect("checked");
    let d0 = Chains::of(&f0, &l0).expect("real chains");
    let _ = cert_lift::lift_with(&f0, &base_checked, &Io::of(&l0), "base", Some(&d0))
        .expect("baseline lift");
    let w0 = d0.wide().expect("wide groups");
    let (base_runs, base_undone) = (w0.runs(), w0.undone());
    assert!(
        base_runs > 0 && base_undone > 0,
        "expected fast walks ran ({base_runs}) and undone ({base_undone})"
    );

    // Corrupt a single inverse instruction of a fast walk in `main` (scanning
    // blocks in reverse where the uncompute half lives) while keeping the
    // forward fast walk intact (`runs == base_runs`, `undone < base_undone`),
    // so the fast forward tag `wa` is left dirty on private internal ancillas.
    let mut found = None;
    'search: for bi in (0..l0.module.main.blocks.len()).rev() {
        let len = l0.module.main.blocks[bi].body.len();
        if len < 32 {
            continue;
        }
        for ii in (0..len).rev() {
            let MirInstr::Update { op, .. } = l0.module.main.blocks[bi].body[ii] else {
                continue;
            };
            let mut bad_mod = l0.module.clone();
            if let MirInstr::Update { op: dst_op, .. } =
                &mut std::sync::Arc::make_mut(&mut bad_mod.main.blocks[bi]).body[ii]
            {
                *dst_op = match op {
                    UpdateOp::Add => UpdateOp::Sub,
                    UpdateOp::Sub => UpdateOp::Add,
                    UpdateOp::Xor => UpdateOp::Add,
                    UpdateOp::Rotl => UpdateOp::Rotr,
                    UpdateOp::Rotr => UpdateOp::Rotl,
                };
            }
            let Ok(bad_checked) = recant_mir::wf::check(&bad_mod) else {
                continue;
            };
            let d_mut = Chains::of(&f0, &l0).expect("chains");
            let Ok(cert) = cert_lift::lift_with(
                &f0,
                &bad_checked,
                &Io::of(&l0),
                "q16::round_div fast-path dirty-ancilla inverse mutant",
                Some(&d_mut),
            ) else {
                continue;
            };
            let wm = d_mut.wide().expect("wide");
            if wm.runs() == base_runs && wm.undone() < base_undone {
                assert!(cert.query.contains(recant_smt::rmir_wide::MARK));
                found = Some((bi, ii, wm.runs(), wm.undone(), cert));
                break 'search;
            }
        }
    }
    let (bi, ii, runs, undone, bad_cert) =
        found.expect("located a fast-walk inverse Update to corrupt");
    println!(
        "MUTATED fast-walk inverse at main.blocks[{bi}].body[{ii}]: runs={runs}/{base_runs}, undone={undone}/{base_undone}"
    );
    assert_refuted(
        &prove(&cache, &bad_cert),
        "q16::round_div fast-path dirty-ancilla inverse mutant",
    );
}
