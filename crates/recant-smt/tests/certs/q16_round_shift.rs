#[path = "../../../recant-lift/tests/support/q16_round_shift_ir.rs"]
pub(crate) mod q16_round_shift_ir;

use crate::key_gen_ir;
use crate::support::z3;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_wide128::{Group, Op};
use recant_smt::rmir_div::Chains;
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_struct, lift_wide128, sim_lift, solver};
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
    q16_round_shift_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    q16_round_shift_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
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
fn q16_round_shift_readers_agree_refuse_near_misses_and_build_certs() {
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let (sym0, sym2) = (
        q16_round_shift_ir::symbol(ir0),
        q16_round_shift_ir::symbol(ir2),
    );
    let low0 = lowered(ir0, &sym0);
    let low2 = lowered(ir2, &sym2);
    assert!(!low0.iter().any(|(_, l)| l.contains("i128")));
    let code = |ls: &[(usize, String)]| {
        ls.iter()
            .filter(|(_, l)| !l.trim_start().starts_with("#dbg_"))
            .count()
    };
    assert_eq!(code(&low0), code(&low2), "dbg0 and dbg2 code lines match");

    let outer = key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    if let Some(osym) = q16_round_shift_ir::try_symbol(outer) {
        assert_eq!(code(&lowered(outer, &osym)), code(&low0));
    }

    for (tag, ir, sym) in [("dbg0", ir0, &sym0), ("dbg2", ir2, &sym2)] {
        let (f, l) = both(ir, sym);
        assert_eq!(f.params.len(), 5);
        assert_eq!(f.rets, vec![32; 4]);
        let ops: Vec<&Op> = f.wide.iter().map(|g| &g.op).collect();
        for (kind, has) in [
            ("param", ops.iter().any(|o| matches!(o, Op::Param))),
            (
                "zext32",
                ops.iter().filter(|o| matches!(o, Op::Zext32)).count() == 2,
            ),
            ("ashr_var", ops.iter().any(|o| matches!(o, Op::AshrVar(_)))),
            ("lshr_var", ops.iter().any(|o| matches!(o, Op::LshrVar(_)))),
            ("and 1", ops.iter().any(|o| matches!(o, Op::And(1)))),
            ("add", ops.iter().any(|o| matches!(o, Op::Add(_)))),
            ("store", ops.iter().any(|o| matches!(o, Op::Store))),
        ] {
            assert!(has, "{tag}: missing {kind}");
        }
        let d = Chains::of(&f, &l).expect("rmir_wide chains");
        let w = d.wide().expect("four-word summary");
        assert!(w.len() >= 2, "{tag}: summarizes wide128 shifts");

        let certs = certificates(&f, &l, &format!("q16::round_shift {tag}"));
        assert_eq!(certs.len(), 5);
        let (_, lift_c) = &certs[1];
        let (_, sim_c) = &certs[2];
        assert!(lift_c.query.contains(recant_smt::rmir_wide::MARK));
        assert!(sim_c.query.contains(recant_smt::rmir_wide::MARK));
        for (req, bv_op) in [
            ("lift-wide128 ashr_var", "bvashr"),
            ("lift-wide128 lshr_var", "bvlshr"),
        ] {
            let m = lift_c
                .lemmas
                .iter()
                .find(|m| m.name == req)
                .unwrap_or_else(|| panic!("{tag}: missing {req}"));
            assert!(!m.query.contains("declare-fun sh"), "{req}: concrete op");
            assert!(m.query.contains(bv_op), "{req}: uses concrete {bv_op}");
            assert!(m.query.contains("plan_stage_64"), "{req}: stage 64 bound");
            assert!(m.query.contains("plan_stage_1"), "{req}: stage 1 bound");
            assert!(m.query.contains("plan_step_64"), "{req}: step 64 bound");
            assert!(m.query.contains("plan_step_1"), "{req}: step 1 bound");
            assert!(certs[0].1.lemmas.iter().any(|x| x.name == req), "{req}");
            assert!(sim_c.lemmas.iter().any(|x| x.name == req), "{req}");
        }
        let mut oob_off = f
            .wide
            .iter()
            .find(|g| matches!(g.op, Op::LshrVar(_)))
            .expect("lshr_var group")
            .clone();
        oob_off.words[0].off = 4;
        assert!(
            lift_wide128::lemma(&oob_off).is_err(),
            "{tag}: rejects off=4"
        );
        let mut oob_c = f
            .wide
            .iter()
            .find(|g| matches!(g.op, Op::AshrVar(_)))
            .expect("ashr_var group")
            .clone();
        oob_c.words[0].c = 4;
        assert!(lift_wide128::lemma(&oob_c).is_err(), "{tag}: rejects c=4");
    }

    let (_, l0) = both(ir0, &sym0);
    for m in q16_round_shift_ir::mutants(ir0) {
        let _ = lowered(&m.ir, &m.sym);
        let f_bad = llvm_ir::read(&m.ir, &m.sym).unwrap_or_else(|e| panic!("{}: {e}", m.what));
        assert!(lift_struct::certificate(&f_bad, &l0, m.what).is_err());
        assert!(Chains::of(&f_bad, &l0).is_none());
    }
    let l2a = q16_round_shift_ir::lshr_to_ashr_structural(ir0);
    let _ = lowered(&l2a.ir, &l2a.sym);
    let f_l2a = llvm_ir::read(&l2a.ir, &l2a.sym).expect("lshr->ashr reads");
    assert!(lift_struct::certificate(&f_l2a, &l0, l2a.what).is_err());

    let misses = q16_round_shift_ir::near_misses(ir0);
    assert_eq!(misses.len(), 22);
    for nm in &misses {
        let (lifter, checker) = if nm.lowered {
            (
                recant_lift::wide128_arith::lowered(&nm.ir, &nm.read)
                    .expect_err(nm.what)
                    .1,
                recant_smt::llvm_wide128_arith::lowered(&nm.ir, &nm.read).expect_err(nm.what),
            )
        } else {
            (
                recant_lift::lift(&nm.ir, &nm.read)
                    .expect_err(nm.what)
                    .to_string(),
                llvm_ir::read(&nm.ir, &nm.read).expect_err(nm.what),
            )
        };
        assert!(lifter.contains(&nm.lifter), "lifter {}: {lifter}", nm.what);
        assert!(
            checker.contains(&nm.checker),
            "checker {}: {checker}",
            nm.what
        );
        assert!(llvm_ir::read(&nm.ir, &nm.read).is_err(), "{}", nm.what);
        assert!(recant_lift::lift(&nm.ir, &nm.read).is_err(), "{}", nm.what);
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
fn q16_round_shift_proves_cold_and_refutes_mutants_with_z3() {
    let t0 = Instant::now();
    let tmp = TempCache::new("q16-round-shift");
    assert_eq!(tmp.count(), 0, "cold cache starts empty");
    let cache = tmp.cache();
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let (sym0, sym2) = (
        q16_round_shift_ir::symbol(ir0),
        q16_round_shift_ir::symbol(ir2),
    );

    let (f0, l0) = both(ir0, &sym0);
    for c in lift_wide128::lemmas(&f0.wide).expect("wide128 lemmas") {
        let v = prove(&cache, &c);
        println!(
            "PROVED dbg0 {} ({} bytes): {:?} in {:.3} s, rlimit {}",
            c.name,
            c.query.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
        assert_eq!(v.outcome, Outcome::Proved, "{}", c.name);
    }

    let mut proved = 0usize;
    for (tag, ir, sym) in [("dbg0", ir0, &sym0), ("dbg2", ir2, &sym2)] {
        let (f, l) = both(ir, sym);
        for (kind, c) in certificates(&f, &l, &format!("q16::round_shift {tag}")) {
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

    for m in q16_round_shift_ir::mutants(ir0) {
        let l_mut = recant_lift::lift(&m.ir, &m.sym).expect("mutant lifts");
        let err = lift_struct::certificate(&f0, &l_mut, m.what).unwrap_err();
        println!("REFUSED lift-struct mutant `{}`: {err}", m.what);
        let c_mut = l_mut.checked().expect("mutant checked");
        let lc = cert_lift::lift(&f0, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        assert_refuted(&prove(&cache, &lc), &format!("mutant `{}` lift", m.what));
        let sc = sim_lift::lift(&f0, &l_mut, m.what).expect("lift-sim");
        assert_refuted(
            &prove(&cache, &sc),
            &format!("mutant `{}` lift-sim", m.what),
        );
    }

    let l2a = q16_round_shift_ir::lshr_to_ashr_structural(ir0);
    let l_l2a = recant_lift::lift(&l2a.ir, &l2a.sym).expect("lshr->ashr lifts");
    let err = lift_struct::certificate(&f0, &l_l2a, l2a.what).unwrap_err();
    println!("REFUSED lift-struct mutant `{}`: {err}", l2a.what);

    let (base_ir, l2a_unmasked) = q16_round_shift_ir::lshr_to_ashr_unmasked_pair(ir0);
    let f_base = llvm_ir::read(&base_ir, &l2a_unmasked.sym).expect("base reads");
    let l_bad = recant_lift::lift(&l2a_unmasked.ir, &l2a_unmasked.sym).expect("bad lifts");
    let c_bad = l_bad.checked().expect("bad checked");
    assert_refuted(
        &prove(
            &cache,
            &cert_lift::lift(&f_base, &c_bad, &Io::of(&l_bad), l2a_unmasked.what).expect("lift"),
        ),
        "mutant `lshr -> ashr (unmasked shift result)` lift",
    );
    assert_refuted(
        &prove(
            &cache,
            &sim_lift::lift(&f_base, &l_bad, l2a_unmasked.what).expect("lift-sim"),
        ),
        "mutant `lshr -> ashr (unmasked shift result)` lift-sim",
    );

    let bad_groups = [
        bad_group(
            &f0,
            "ashr_var: shift word reads b.w1 instead of b.w0",
            |g| matches!(g.op, Op::AshrVar(_)),
            |g| g.words[0].c = 1,
        ),
        bad_group(
            &f0,
            "ashr_var: input lane 1 reads a.w2",
            |g| matches!(g.op, Op::AshrVar(_)),
            |g| g.words[1].from = format!("{}.w2", g.operand),
        ),
        bad_group(
            &f0,
            "lshr_var: output word 0 takes lane 1",
            |g| matches!(g.op, Op::LshrVar(_)),
            |g| g.words[0].off = 1,
        ),
        bad_group(
            &f0,
            "lshr_var: shift word reads b.w1 instead of b.w0",
            |g| matches!(g.op, Op::LshrVar(_)),
            |g| g.words[0].c = 1,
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
    let err = sim_backend::backend(&checked, &bad_pisa, "q16::round_shift pisa mutant")
        .expect_err("structural backend-sim must refuse mutated PISA-T");
    println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {err}");
    let bw = sim_backend::backend_words(&checked, &bad_pisa, "q16::round_shift pisa mutant")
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
