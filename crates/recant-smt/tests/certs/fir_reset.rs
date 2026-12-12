use crate::support::z3;
use crate::{fir_reset_ir, fir_reset_near};
use recant_backend::compile_mem;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::rmir::Target;
use recant_smt::solver::{self, ATTEMPT_RLIMIT};
use recant_smt::{
    cert_lift, lift_mem, lift_store, lift_struct, sim_backend, sim_invert, sim_lift, sim_lower,
};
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
    fir_reset_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    fir_reset_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg0() -> &'static str {
    fir_reset_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg2() -> &'static str {
    fir_reset_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str, cap: u32) -> (fir_reset_ir::FirInfo, Func, Lifted) {
    let info = fir_reset_ir::inspect(ir, sym);
    let rw = info.rw_spec();
    let opts = [(rw.as_str(), cap)];
    let f = llvm_ir::read_with(ir, sym, &opts).unwrap_or_else(|e| panic!("checker `{sym}`: {e}"));
    let l =
        recant_lift::lift_with(ir, sym, &opts).unwrap_or_else(|e| panic!("lifter `{sym}`: {e}"));
    (info, f, l)
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    assert_eq!((&a.name, &a.query), (&b.name, &b.query));
    for (x, y) in a.lemmas.iter().zip(&b.lemmas) {
        same_cert(x, y);
    }
}

fn certs_for(f: &Func, l: &Lifted, label: &str) -> Vec<(&'static str, Certificate)> {
    let w = l.memory.as_ref().expect("wrapped memory");
    let c_scalar = l.checked().expect("checked scalar");
    let c_mem = wf::check(&w.module).expect("checked mem");
    let core_prog = recant_ast::lower::lower(&w.program).expect("core terms");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let fwd = sim_backend::fallbacks(&c_mem, &p, false).expect("fwd fallbacks");
    let bwd = sim_backend::backward_fallbacks(&c_mem, &p).expect("bwd fallbacks");
    assert_eq!(
        (fwd.spans, fwd.paths, fwd.links, fwd.transfers, fwd.exchs),
        (0, 0, 0, 0, 0),
        "{label}: zero forward backend fallbacks"
    );
    assert_eq!(
        (bwd.spans, bwd.paths, bwd.links, bwd.transfers, bwd.exchs),
        (0, 0, 0, 0, 0),
        "{label}: zero backward backend fallbacks"
    );
    vec![
        (
            "lift",
            cert_lift::lift(f, &c_scalar, &cert_lift::Io::of(l), label).expect("lift"),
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
            "invert-sim",
            sim_invert::invert(&c_mem, Target::Main, label).expect("invert-sim"),
        ),
        (
            "lower-sim",
            sim_lower::lower_sim(&core_prog, &c_mem, Target::Main, label).expect("lower-sim"),
        ),
        (
            "backend-sim",
            sim_backend::backend(&c_mem, &p, label).expect("backend-sim"),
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
fn fir_reset_dual_readers_certs_near_misses_and_mutants() {
    let mut dbg0_certs: Vec<(u32, Vec<(&'static str, Certificate)>)> = Vec::new();
    for (tag, ir) in [
        ("whole dbg0", whole_dbg0()),
        ("whole dbg2", whole_dbg2()),
        ("standalone dbg0", standalone_dbg0()),
        ("standalone dbg2", standalone_dbg2()),
    ] {
        let sym = fir_reset_ir::reset_sym(ir);
        for cap in [1u32, 2, 3, 4] {
            let label = format!("{tag} cap={cap}");
            let (info, f, l) = both(ir, &sym, cap);
            let want_rets = vec![16u32; cap as usize];
            assert_eq!(
                (&f.rets, &l.out_widths),
                (&want_rets, &want_rets),
                "{label}"
            );
            assert_eq!((f.slices.len(), l.slices.len()), (1, 1), "{label}");
            assert_eq!(
                (&f.slices[0].ptr, &f.slices[0].len, f.slices[0].capacity),
                (&info.rw_spec(), &info.hist_len_ssa, cap)
            );
            assert!(l.unrolled.is_empty(), "{label}: acyclic clear");

            let fm = f.memory.as_ref().expect("checker memory");
            let lm = &l.memory.as_ref().expect("lifter memory").memory;
            assert_eq!(
                (
                    fm.arrays.len(),
                    fm.arrays[0].base,
                    fm.arrays[0].len(),
                    fm.arrays[1].len(),
                    fm.arrays[1].shadow.is_some(),
                    fm.msize
                ),
                (2, 0, 6, cap, true, lm.msize()),
                "{label}: memory layout parity"
            );

            if tag.starts_with("whole") {
                let certs_a = certs_for(&f, &l, &format!("cap={cap}"));
                let certs_b = certs_for(&f, &l, &format!("cap={cap}"));
                assert_eq!(certs_a.len(), 8);
                for ((_, a), (_, b)) in certs_a.iter().zip(&certs_b) {
                    same_cert(a, b);
                }
                if tag == "whole dbg0" {
                    dbg0_certs.push((cap, certs_a));
                } else {
                    let (_, ref_certs) = dbg0_certs
                        .iter()
                        .find(|(c0, _)| *c0 == cap)
                        .expect("dbg0 certs");
                    for ((_, a), (_, b)) in ref_certs.iter().zip(&certs_a) {
                        same_cert(a, b);
                    }
                }
            }
        }
    }

    for &(cap, ref certs) in &dbg0_certs {
        let ls = &certs[2].1;
        for req in [
            "lift-rule slice access bound",
            "lift-rule store",
            "lift-rule store history",
        ] {
            assert!(
                ls.lemmas.iter().any(|c| c.name == req),
                "cap={cap}: missing `{req}` lemma"
            );
        }
        assert!(
            ls.lemmas.iter().any(|c| c.name.contains("shl")),
            "cap={cap}: missing shl rule lemma"
        );
        assert!(
            ls.lemmas.iter().any(|c| c.name.contains("icmp")),
            "cap={cap}: missing icmp rule lemma"
        );
        let lmem = &certs[3].1;
        assert!(lmem.query.contains(":named pre_slice_word_0"), "cap={cap}");
        assert!(lmem.query.contains(":named pre_word_1"), "cap={cap}");
    }

    let ir0 = whole_dbg0();
    let sym0 = fir_reset_ir::reset_sym(ir0);
    let misses = fir_reset_near::near_misses(ir0);
    assert!(
        misses.len() >= 50,
        "expected >= 50 near misses, got {}",
        misses.len()
    );
    for nm in &misses {
        let opts: Vec<(&str, u32)> = nm.opts.iter().map(|(k, c)| (k.as_str(), *c)).collect();
        let lifter = match recant_lift::lift_with(&nm.ir, &sym0, &opts) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("lifter unexpectedly accepted near miss `{}`", nm.what),
        };
        let checker = match llvm_ir::read_with(&nm.ir, &sym0, &opts) {
            Err(e) => e,
            Ok(_) => panic!("checker unexpectedly accepted near miss `{}`", nm.what),
        };
        assert!(
            lifter.contains(nm.lifter),
            "lifter near miss `{}`: want `{}`, got `{lifter}`",
            nm.what,
            nm.lifter
        );
        assert!(
            checker.contains(nm.checker),
            "checker near miss `{}`: want `{}`, got `{checker}`",
            nm.what,
            nm.checker
        );
    }

    let (info0, f0, _) = both(ir0, &sym0, 4);
    for m in fir_reset_ir::mutants(ir0) {
        let spec = m.spec_override.clone().unwrap_or_else(|| info0.rw_spec());
        let f_bad = llvm_ir::read_with(&m.ir, &sym0, &[(&spec, 4)])
            .unwrap_or_else(|e| panic!("checker mutant `{}`: {e}", m.what));
        let l_bad = recant_lift::lift_with(&m.ir, &sym0, &[(&spec, 4)])
            .unwrap_or_else(|e| panic!("lifter mutant `{}`: {e}", m.what));
        assert_eq!(f_bad.rets, f0.rets);
        if m.spec_override.is_some() {
            assert!(
                lift_mem::wrapper(&f0, &l_bad, m.what).is_err(),
                "lift-mem must refuse wrong-offset mutant `{}`",
                m.what
            );
        } else {
            assert!(
                lift_struct::certificate(&f0, &l_bad, m.what).is_err(),
                "lift-struct must refuse mutant `{}`",
                m.what
            );
        }
    }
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

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn fir_reset_proves_cold_and_refutes_mutants_with_z3() {
    let t0 = Instant::now();
    let tmp = TempCache::new("fir-reset");
    assert_eq!(tmp.count(), 0, "cold cache starts empty");
    let cache = tmp.cache();
    let z3 = z3();

    let mut proved = 0usize;
    for (tag, ir) in [("dbg0", whole_dbg0()), ("dbg2", whole_dbg2())] {
        let sym = fir_reset_ir::reset_sym(ir);
        let caps: &[u32] = if tag == "dbg0" {
            &[1, 2, 3, 4]
        } else {
            &[1, 2, 4]
        };
        for &cap in caps {
            let label = format!("fir::Fir::reset {tag} cap={cap}");
            let (_, f, l) = both(ir, &sym, cap);
            for (kind, c) in certs_for(&f, &l, &label) {
                let v = cert::prove_in(&z3, &cache, &c, ATTEMPT_RLIMIT).expect("solver runs");
                println!(
                    "PROVED {tag} cap={cap} {kind} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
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
    }
    assert_eq!(proved, 56, "(4 dbg0 + 3 dbg2) x 8 certs");
    let after_proofs = tmp.count();
    assert!(after_proofs > 0, "cold cache populated");
    println!("COLD_CACHE_PROOFS: 0 -> {after_proofs}");

    let ir0 = whole_dbg0();
    let sym0 = fir_reset_ir::reset_sym(ir0);
    let (info0, f0, l0) = both(ir0, &sym0, 4);
    let rw = info0.rw_spec();

    for m in fir_reset_ir::mutants(ir0) {
        if let Some(spec) = m.spec_override {
            let l_bad = recant_lift::lift_with(&m.ir, &sym0, &[(&spec, 4)]).expect("mutant lifts");
            let err = lift_mem::wrapper(&f0, &l_bad, m.what).expect_err("lift-mem refuses");
            println!("REFUSED lift-mem mutant `{}`: {err}", m.what);
            continue;
        }
        let l_mut = recant_lift::lift_with(&m.ir, &sym0, &[(&rw, 4)]).expect("mutant lifts");
        let err = lift_struct::certificate(&f0, &l_mut, m.what).expect_err("lift-struct refuses");
        println!("REFUSED lift-struct mutant `{}`: {err}", m.what);
        let c_mut = l_mut.checked().expect("checked");
        let lc = cert_lift::lift(&f0, &c_mut, &cert_lift::Io::of(&l_mut), m.what).expect("lift");
        let vl = cert::prove_in(&z3, &cache, &lc, ATTEMPT_RLIMIT).expect("solver runs");
        assert_refuted(&vl, &format!("mutant `{}` lift", m.what));
        let sc = sim_lift::lift(&f0, &l_mut, m.what).expect("lift-sim");
        let vs = cert::prove_in(&z3, &cache, &sc, ATTEMPT_RLIMIT).expect("solver runs");
        assert_refuted(&vs, &format!("mutant `{}` lift-sim", m.what));
    }

    let (_, f2, l2) = both(ir0, &sym0, 2);
    let c2 = l2.checked().expect("checked");

    let mut f_shl2 = f2.clone();
    for ins in &mut f_shl2.blocks[0].insts {
        if let Kind::Bin { op, b, .. } = &mut ins.kind
            && op == "shl"
        {
            *b = Arg::Int(2);
            break;
        }
    }
    let st_in_shl2 = f_shl2
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| matches!(i.kind, Kind::Store { .. }))
        .expect("store")
        .clone();
    let shl2_lemmas = lift_store::lemmas(&f_shl2, &st_in_shl2).expect("lemmas");
    let shl2_bnd = shl2_lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice access bound")
        .expect("slice access bound");
    let v_shl2 = cert::prove_in(&z3, &cache, shl2_bnd, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(&v_shl2, "exact byte-count mutant (shl 1 -> 2 OOB bound)");

    let mut f_oob = f2.clone();
    let mut bad_st = None;
    for blk in &mut f_oob.blocks {
        for ins in &mut blk.insts {
            if let Kind::Store { off, .. } = &mut ins.kind {
                *off = 2;
                bad_st = Some(ins.clone());
                break;
            }
        }
        if bad_st.is_some() {
            break;
        }
    }
    let oob_lemmas = lift_store::lemmas(&f_oob, &bad_st.expect("store")).expect("oob lemmas");
    let oob_bnd = oob_lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice access bound")
        .expect("slice access bound");
    let v_oob = cert::prove_in(&z3, &cache, oob_bnd, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(&v_oob, "OOB slice access bound mutant (off = cap)");

    let mut f_val1 = f2.clone();
    for blk in &mut f_val1.blocks {
        for ins in &mut blk.insts {
            if let Kind::Store { val, .. } = &mut ins.kind {
                *val = Arg::Int(1);
                break;
            }
        }
    }
    let lc_val = cert_lift::lift(&f_val1, &c2, &cert_lift::Io::of(&l2), "store 1").expect("lift");
    let v_val = cert::prove_in(&z3, &cache, &lc_val, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(&v_val, "non-zero store value mutant (0 -> 1) lift");

    let mut f_off1 = f2.clone();
    for blk in &mut f_off1.blocks {
        for ins in &mut blk.insts {
            if let Kind::Icmp { pred, a, .. } = &mut ins.kind
                && pred == "ult"
                && *a == Arg::Int(2)
            {
                *a = Arg::Int(4);
            }
        }
    }
    let lc_off = cert_lift::lift(&f_off1, &c2, &cert_lift::Io::of(&l2), "off-by-1").expect("lift");
    let v_off = cert::prove_in(&z3, &cache, &lc_off, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(&v_off, "byte-count threshold mutant (2 -> 4) lift");

    let mut f_nonact = f2.clone();
    for blk in &mut f_nonact.blocks {
        for ins in &mut blk.insts {
            if let Kind::Icmp { pred, a, .. } = &mut ins.kind
                && pred == "ult"
                && *a == Arg::Int(2)
            {
                *a = Arg::Int(0);
            }
        }
    }
    let lc_na = cert_lift::lift(&f_nonact, &c2, &cert_lift::Io::of(&l2), "nonact").expect("lift");
    let v_na = cert::prove_in(&z3, &cache, &lc_na, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(
        &v_na,
        "non-active word clobber mutant (threshold 2 -> 0) lift",
    );

    let w0 = l0.memory.as_ref().expect("wrapped memory");
    let c0 = wf::check(&w0.module).expect("checked mem");
    let mut bad_pisa = compile_mem(&c0, w0.msize()).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_pisa);
    let err = sim_backend::backend(&c0, &bad_pisa, "fir::Fir::reset pisa mutant")
        .expect_err("backend-sim refuses mutated PISA-T");
    println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {err}");
    let berr = sim_backend::backend_back(&c0, &bad_pisa, "fir::Fir::reset pisa mutant back")
        .expect_err("backend-back-sim refuses mutated PISA-T");
    println!("REFUSED PISA-T mutant ({desc}) by backend-back-sim: {berr}");
    let bw = sim_backend::backend_words(&c0, &bad_pisa, "fir::Fir::reset pisa mutant words")
        .expect("backend_words builds");
    let v_bw = cert::prove_in(&z3, &cache, &bw, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(&v_bw, &format!("PISA-T mutant ({desc}) backend_words"));

    let total_entries = tmp.count();
    println!(
        "COLD_CACHE_TOTAL: 0 -> {total_entries}, TOTAL_Z3_SECS: {:.2}",
        t0.elapsed().as_secs_f64()
    );
}
