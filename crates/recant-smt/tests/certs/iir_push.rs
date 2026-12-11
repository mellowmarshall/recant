//! Independent checker, dual-reader parity, near-miss refusal, semantic mutant
//! refutation, OOB bound refutation, PISA-T mutant, and cold Z3 5.3.3 proof
//! suite for untouched production `recant_workloads::iir::CascadeQ14::push` on
//! RV32IM (`debuginfo=0` and `debuginfo=2`, whole-crate and standalone, #1825).

use crate::support::z3;
use crate::{iir_push_ir, iir_push_near};
use recant_backend::compile_mem;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64::Group;
use recant_smt::rmir::Target;
use recant_smt::solver::{self, ATTEMPT_RLIMIT};
use recant_smt::{
    cert_split, lift_mem, lift_struct, lift_two64, llvm_unroll, sim_backend, sim_invert, sim_lift,
    sim_lower,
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
    iir_push_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    iir_push_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg0() -> &'static str {
    iir_push_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg2() -> &'static str {
    iir_push_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str, cap_ro: u32, cap_rw: u32) -> (iir_push_ir::IirInfo, Func, Lifted) {
    let info = iir_push_ir::inspect(ir, sym);
    let (ro, rw) = (info.ro_spec(), info.rw_spec());
    let opts = [(ro.as_str(), cap_ro), (rw.as_str(), cap_rw)];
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
fn iir_cascade_push_dual_readers_certs_near_misses_and_mutants() {
    for (tag, ir) in [
        ("whole dbg0", whole_dbg0()),
        ("whole dbg2", whole_dbg2()),
        ("standalone dbg0", standalone_dbg0()),
        ("standalone dbg2", standalone_dbg2()),
    ] {
        let sym = iir_push_ir::push_sym(ir);
        for cap in [1u32, 2, 4] {
            let label = format!("{tag} cap={cap}");
            let (info, f, l) = both(ir, &sym, cap, cap);
            let want_rets = vec![16u32; 1 + (4 * cap as usize)];
            assert_eq!(
                (&f.rets, &l.out_widths),
                (&want_rets, &want_rets),
                "{label}"
            );
            assert_eq!((f.slices.len(), l.slices.len()), (2, 2), "{label}");
            assert_eq!(
                (&f.slices[0].ptr, &f.slices[0].len, f.slices[0].capacity),
                (&info.ro_spec(), &info.sec_len_ssa, cap)
            );
            assert_eq!(
                (&f.slices[1].ptr, &f.slices[1].len, f.slices[1].capacity),
                (&info.rw_spec(), &info.st_len_ssa, cap)
            );
            assert!(!f.groups.is_empty(), "{label}: two64 groups present");

            let fm = f.memory.as_ref().expect("checker memory");
            let lm = &l.memory.as_ref().expect("lifter memory").memory;
            assert_eq!(
                (
                    fm.arrays.len(),
                    fm.arrays[0].base,
                    fm.arrays[1].len(),
                    fm.arrays[2].len(),
                    fm.arrays[2].shadow.is_some(),
                    fm.msize
                ),
                (3, 0, 5 * cap, 4 * cap, true, lm.msize()),
                "{label}: memory layout parity"
            );

            if tag.starts_with("whole") {
                let certs_a = certs_for(&f, &l, &label);
                let certs_b = certs_for(&f, &l, &label);
                assert_eq!(certs_a.len(), 6);
                for ((_, a), (_, b)) in certs_a.iter().zip(&certs_b) {
                    same_cert(a, b);
                }
                let ls = &certs_a[0].1;
                for req in [
                    "lift-rule slice access bound",
                    "lift-rule store",
                    "lift-rule store history",
                    "lift-rule load of a written array",
                    "lift-rule load",
                ] {
                    assert!(
                        ls.lemmas.iter().any(|c| c.name == req),
                        "{label}: missing `{req}` lemma"
                    );
                }
                assert!(
                    ls.lemmas
                        .iter()
                        .any(|c| c.name.starts_with("lift-rule two-word ")),
                    "{label}: missing lift-rule two-word lemmas"
                );
                let lmem = &certs_a[1].1;
                assert!(lmem.query.contains(":named pre_slice_word_0"), "{label}");
                assert!(lmem.query.contains(":named pre_slice_word_1"), "{label}");
                assert!(lmem.query.contains(":named pre_narrow_1"), "{label}");
                assert!(lmem.query.contains(":named pre_word_2"), "{label}");
            }
        }
    }

    // Asymmetric capacity parity.
    let ir0 = whole_dbg0();
    let sym0 = iir_push_ir::push_sym(ir0);
    let (info0, f_asym, l_asym) = both(ir0, &sym0, 4, 2);
    assert_eq!(f_asym.rets.len(), 1 + 8);
    lift_struct::certificate(&f_asym, &l_asym, "asym (4, 2)").expect("asym lift-struct");
    lift_mem::wrapper(&f_asym, &l_asym, "asym (4, 2)").expect("asym lift-mem");

    // Dual-reader near misses: every single near miss refused by BOTH readers.
    let misses = iir_push_near::near_misses(ir0);
    assert!(
        misses.len() >= 35,
        "expected >= 35 near misses, got {}",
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

    // All 8 semantic IR mutants read/lift cleanly and fail lift-struct against real f0.
    let (_, f0, _) = both(ir0, &sym0, 1, 1);
    let (ro, rw) = (info0.ro_spec(), info0.rw_spec());
    for m in iir_push_ir::mutants(ir0) {
        let f_bad = llvm_ir::read_with(&m.ir, &sym0, &[(&ro, 1), (&rw, 1)])
            .unwrap_or_else(|e| panic!("checker mutant `{}`: {e}", m.what));
        let l_bad = recant_lift::lift_with(&m.ir, &sym0, &[(&ro, 1), (&rw, 1)])
            .unwrap_or_else(|e| panic!("lifter mutant `{}`: {e}", m.what));
        assert!(
            lift_struct::certificate(&f0, &l_bad, m.what).is_err(),
            "lift-struct must refuse mutant `{}`",
            m.what
        );
        assert_eq!(f_bad.rets, f0.rets);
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

fn bad_two64(
    f: &Func,
    what: &'static str,
    pick: impl Fn(&Group) -> bool,
    edit: impl Fn(&mut Group),
) -> (&'static str, Group) {
    let mut g = f
        .groups
        .iter()
        .find(|g| pick(g))
        .unwrap_or_else(|| panic!("group for {what}"))
        .clone();
    edit(&mut g);
    (what, g)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn iir_cascade_push_proves_cold_and_refutes_mutants_with_z3() {
    let t0 = Instant::now();
    let tmp = TempCache::new("iir-cascade-push");
    assert_eq!(tmp.count(), 0, "cold cache starts empty");
    let cache = tmp.cache();
    let z3 = z3();

    let mut proved = 0usize;
    for (tag, ir) in [("dbg0", whole_dbg0()), ("dbg2", whole_dbg2())] {
        let sym = iir_push_ir::push_sym(ir);
        for cap in [1u32, 2, 4] {
            let label = format!("iir::CascadeQ14::push {tag} cap={cap}");
            let (_, f, l) = both(ir, &sym, cap, cap);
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
    assert_eq!(proved, 36, "2 dbg x 3 caps x 6 certs");
    let after_proofs = tmp.count();
    assert!(after_proofs > 0, "cold cache populated");
    println!("COLD_CACHE_PROOFS: 0 -> {after_proofs}");

    // Refuse all 8 real-IR semantic mutants via lift-struct, and refute the
    // state-delay swap mutant live in Z3 via split lift-sim.
    let ir0 = whole_dbg0();
    let sym0 = iir_push_ir::push_sym(ir0);
    let (info0, f0, l0) = both(ir0, &sym0, 1, 1);
    let f0_unrolled = llvm_unroll::by(&f0, &l0.unrolled).expect("unroll f0");
    let (ro, rw) = (info0.ro_spec(), info0.rw_spec());
    for m in iir_push_ir::mutants(ir0) {
        let l_mut = recant_lift::lift_with(&m.ir, &sym0, &[(&ro, 1), (&rw, 1)])
            .unwrap_or_else(|e| panic!("mutant `{}` lifts: {e}", m.what));
        let err = lift_struct::certificate(&f0, &l_mut, m.what)
            .expect_err("lift-struct must refuse semantic mutant");
        println!("REFUSED lift-struct mutant `{}`: {err}", m.what);
        if m.what == "swap x1/x2 delay stores" {
            let sc = sim_lift::lift(&f0, &l_mut, m.what).expect("mutant lift-sim cert");
            let v = cert_split::prove_in(&z3, &cache, &sc, 2_000_000).expect("solver runs");
            assert_refuted(&v, &format!("mutant `{}` lift-sim", m.what));
        }
    }

    // Refute corrupted two-word 64-bit group lemmas from real CascadeQ14::push
    // live with Z3 (rounding bias, shift, lower/upper clamp, feedback sub, mul).
    let bad_groups = [
        bad_two64(
            &f0,
            "two64 add 8192 -> 8191",
            |g| matches!(&g.wide.kind, Kind::Bin { op, b: Arg::Int(8192), .. } if op == "add"),
            |g| {
                for ins in &mut g.words {
                    if let Kind::Bin { b: Arg::Int(k), .. } = &mut ins.kind
                        && *k == 8192
                    {
                        *k = 8191;
                    }
                }
            },
        ),
        bad_two64(
            &f0,
            "two64 ashr 14 -> 13",
            |g| matches!(&g.wide.kind, Kind::Bin { op, b: Arg::Int(14), .. } if op == "ashr"),
            |g| {
                for ins in &mut g.words {
                    if let Kind::Bin { b: Arg::Int(k), .. } = &mut ins.kind
                        && *k == 14
                    {
                        *k = 13;
                    }
                }
            },
        ),
        bad_two64(
            &f0,
            "two64 smax -32768 -> -32767",
            |g| matches!(&g.wide.kind, Kind::Intrinsic(n, _) if n == "smax"),
            |g| {
                for ins in &mut g.words {
                    if let Kind::Select(_, _, Arg::Int(k)) = &mut ins.kind
                        && *k == 0xffff_8000
                    {
                        *k = 0xffff_8001;
                    }
                }
            },
        ),
        bad_two64(
            &f0,
            "two64 smin 32767 -> 32766",
            |g| matches!(&g.wide.kind, Kind::Intrinsic(n, _) if n == "smin"),
            |g| {
                for ins in &mut g.words {
                    if let Kind::Select(_, _, Arg::Int(k)) = &mut ins.kind
                        && *k == 32767
                    {
                        *k = 32766;
                    }
                }
            },
        ),
        bad_two64(
            &f0,
            "two64 sub -> add",
            |g| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "sub"),
            |g| {
                if let Some(ins) = g
                    .words
                    .iter_mut()
                    .find(|i| matches!(&i.kind, Kind::Bin { op, .. } if op == "sub"))
                    && let Kind::Bin { op, .. } = &mut ins.kind
                {
                    *op = "add".to_string();
                }
            },
        ),
        bad_two64(
            &f0,
            "two64 mul low word corrupted",
            |g| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "mul"),
            |g| {
                if let Some(ins) = g
                    .words
                    .iter_mut()
                    .find(|i| matches!(&i.kind, Kind::Bin { op, .. } if op == "mul"))
                    && let Kind::Bin { op, .. } = &mut ins.kind
                {
                    *op = "xor".to_string();
                }
            },
        ),
    ];
    for (what, g) in bad_groups {
        let c = lift_two64::lemma(&g).unwrap_or_else(|e| panic!("{what}: {e}"));
        let v = cert::prove_in(&z3, &cache, &c, ATTEMPT_RLIMIT).expect("solver runs");
        assert_refuted(&v, what);
    }

    // Refute an OOB slice access bound mutant (store shifted +4 i16 words past element stride).
    let mut f_oob = f0_unrolled.clone();
    let mut mutated_store = None;
    for blk in &mut f_oob.blocks {
        for ins in &mut blk.insts {
            if let Kind::Store { off, .. } = &mut ins.kind {
                *off = 4;
                mutated_store = Some(ins.clone());
                break;
            }
        }
        if mutated_store.is_some() {
            break;
        }
    }
    let bad_store = mutated_store.expect("state store");
    let oob_lemmas = recant_smt::lift_store::lemmas(&f_oob, &bad_store).expect("oob lemmas");
    let oob_bound = oob_lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice access bound")
        .expect("slice access bound lemma");
    let v_oob = cert::prove_in(&z3, &cache, oob_bound, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(&v_oob, "OOB slice access bound mutant (off = 4 >= 4 * cap)");

    // Refute a compiled PISA-T mutant on full CascadeQ14::push (refused by both
    // backend-sim and backend-back-sim) plus live Z3 refutation via backend_words
    // on CascadeQ14::push's real compiled wrapper load-move slice.
    let w0 = l0.memory.as_ref().expect("wrapped memory");
    let c0 = wf::check(&w0.module).expect("checked mem");
    let mut bad_pisa = compile_mem(&c0, w0.msize()).expect("compiles");
    let desc = mutate_one_pisa_instr(&mut bad_pisa);
    let err = sim_backend::backend(&c0, &bad_pisa, "iir::CascadeQ14::push pisa mutant")
        .expect_err("structural backend-sim must refuse mutated PISA-T");
    println!("REFUSED PISA-T mutant ({desc}) by backend-sim: {err}");
    let berr = sim_backend::backend_back(&c0, &bad_pisa, "iir::CascadeQ14::push pisa mutant back")
        .expect_err("structural backend-back-sim must refuse mutated PISA-T");
    println!("REFUSED PISA-T mutant ({desc}) by backend-back-sim: {berr}");

    let mut load_prog = w0.program.clone();
    load_prog.procs[0].body.truncate(w0.inputs.len());
    let load_mod = recant_mir::lower::lower(&load_prog).expect("lower load moves");
    let load_c = wf::check(&load_mod).expect("checked load moves");
    let mut bad_load = compile_mem(&load_c, w0.msize()).expect("compile load moves");
    let ldesc = mutate_one_pisa_instr(&mut bad_load);
    let lerr = sim_backend::backend(&load_c, &bad_load, "iir::CascadeQ14::push load pisa mutant")
        .expect_err("backend-sim refuses mutated wrapper load PISA-T");
    println!("REFUSED load-slice PISA-T mutant ({ldesc}): {lerr}");
    let bw =
        sim_backend::backend_words(&load_c, &bad_load, "iir::CascadeQ14::push load pisa mutant")
            .expect("backend_words builds");
    let v = cert::prove_in(&z3, &cache, &bw, ATTEMPT_RLIMIT).expect("solver runs");
    assert_refuted(
        &v,
        &format!("load-slice PISA-T mutant ({ldesc}) backend-sim (words)"),
    );

    let total_entries = tmp.count();
    println!(
        "COLD_CACHE_TOTAL: 0 -> {total_entries}, TOTAL_Z3_SECS: {:.2}",
        t0.elapsed().as_secs_f64()
    );
}
