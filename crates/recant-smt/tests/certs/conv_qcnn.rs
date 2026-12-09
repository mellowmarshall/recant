//! Independent checker, dual-reader parity, near-miss refusal, semantic mutant
//! refutation, PISA-T mutant refutation, and cold Z3 5.3.3 proof suite for
//! untouched production `recant_workloads::qconv::Conv2dParams::output_size`,
//! `recant_workloads::qcnn::weight`, and `recant_workloads::qcnn::bias`.

use crate::conv_qcnn_ir::{self, TargetFn};
use crate::support::z3;
use crate::{conv_qcnn_near, key_gen_ir};
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::rmir_div::{Chains, MARK};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_mem, lift_struct, sim_lift, solver};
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
    conv_qcnn_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    conv_qcnn_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    assert_eq!((&a.name, &a.query), (&b.name, &b.query));
    for (x, y) in a.lemmas.iter().zip(&b.lemmas) {
        same_cert(x, y);
    }
}

fn compile_checked(l: &Lifted) -> (wf::Checked<'_>, recant_backend::Compiled) {
    match &l.memory {
        Some(w) => {
            let c = wf::check(&w.module).expect("checked mem");
            let p = recant_backend::compile_mem(&c, w.msize()).expect("compile_mem");
            (c, p)
        }
        None => {
            let c = l.checked().expect("checked scalar");
            let p = recant_backend::compile(&c).expect("compile");
            (c, p)
        }
    }
}

fn certificates(f: &Func, l: &Lifted, label: &str) -> Vec<(&'static str, Certificate)> {
    let c_lift = l.checked().expect("checked scalar");
    let (run, pisa) = compile_checked(l);
    for back in [false, true] {
        assert_eq!(
            sim_backend::fallbacks(&run, &pisa, back).expect("fallbacks"),
            Fallbacks::default(),
            "{label}: zero backend fallbacks (back={back})"
        );
    }
    let bwd = sim_backend::backward_fallbacks(&run, &pisa).expect("bwd fallbacks");
    assert_eq!(
        (bwd.spans, bwd.paths, bwd.links, bwd.transfers, bwd.exchs),
        (0, 0, 0, 0, 0),
        "{label}: zero backward backend fallbacks"
    );
    let build = |k: &str| match k {
        "lift-struct" => lift_struct::certificate(f, l, label).expect(k),
        "lift" => cert_lift::lift(f, &c_lift, &Io::of(l), label).expect(k),
        "lift-sim" => sim_lift::lift(f, l, label).expect(k),
        "lift-mem" => lift_mem::wrapper(f, l, label).expect(k),
        "backend-sim" => sim_backend::backend(&run, &pisa, label).expect(k),
        _ => sim_backend::backend_back(&run, &pisa, label).expect(k),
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

fn named_asserts(query: &str, name_pat: &str) -> Vec<String> {
    let tail = query
        .split_once("(reset)")
        .map_or(query, |(_, after)| after);
    let mut names = Vec::new();
    for line in tail.lines() {
        if line.contains(name_pat) && line.trim_start().starts_with("(assert (! ") {
            let name = line
                .split_once(":named ")
                .expect(":named")
                .1
                .trim_end_matches(')')
                .to_string();
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

fn drop_asserts(query: &str, drop_names: &[&str]) -> String {
    let tags: Vec<String> = drop_names.iter().map(|n| format!(":named {n})")).collect();
    let patched: Vec<&str> = query
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("(assert (! ")
                && tags.iter().any(|t| l.contains(t.as_str()))
            {
                "(assert true)"
            } else {
                l
            }
        })
        .collect();
    patched.join("\n") + "\n"
}

#[test]
fn conv_qcnn_readers_agree_refuse_near_misses_and_build_certs() {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let mut total_certs = 0usize;

    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        let os = conv_qcnn_ir::output_size_sym(ir);
        let wt = conv_qcnn_ir::weight_sym(ir);
        let bs = conv_qcnn_ir::bias_sym(ir);
        for (kind, sym, want_rets, want_chains, want_n) in [
            (
                "Conv2dParams::output_size",
                os.as_str(),
                vec![32, 32],
                2usize,
                6usize,
            ),
            ("qcnn::weight", wt.as_str(), vec![8], 1, 5),
            ("qcnn::bias", bs.as_str(), vec![32], 1, 5),
        ] {
            let label = format!("{tag} {kind}");
            let (f, l) = both(ir, sym);
            assert_eq!(
                (&f.rets, &l.out_widths),
                (&want_rets, &want_rets),
                "{label}"
            );
            let chains = Chains::of(&f, &l).unwrap_or_else(|| panic!("{label}: rmir_div chains"));
            assert_eq!(chains.len(), want_chains, "{label}: chain count");

            let certs = certificates(&f, &l, &label);
            assert_eq!(certs.len(), want_n, "{label}: cert count");
            let (_, lift_c) = &certs[1];
            let (_, sim_c) = &certs[2];
            assert!(lift_c.query.contains(MARK), "{label}: lift MARK");
            assert!(sim_c.query.contains(MARK), "{label}: lift-sim MARK");
            assert!(!lift_c.lemmas.is_empty(), "{label}: lift-div lemmas");
            assert!(!sim_c.lemmas.is_empty(), "{label}: lift-sim div lemmas");
            if kind == "Conv2dParams::output_size" {
                let fm = f.memory.as_ref().expect("checker mem");
                let lm = &l.memory.as_ref().expect("lifter mem").memory;
                assert_eq!((fm.arrays.len(), fm.msize), (1, lm.msize()), "{label}");
                assert_eq!(named_asserts(&lift_c.query, ":named pre_panic_").len(), 3);
                assert_eq!(named_asserts(&sim_c.query, ":named pre_e_panic_").len(), 3);
                assert_eq!(named_asserts(&lift_c.query, ":named pre_divide_").len(), 2);
                assert_eq!(named_asserts(&sim_c.query, ":named pre_e_divide_").len(), 2);
            }
            total_certs += certs.len();
        }
    }
    assert_eq!(total_certs, 32, "12 output_size + 10 weight + 10 bias");

    // Standard key_gen_ir::ir / ir_dbg2 (outer CARGO_INCREMENTAL=0/1) agreement on output_size.
    for (tag, raw) in [
        ("outer-dbg0", key_gen_ir::ir(m, t)),
        ("outer-dbg2", key_gen_ir::ir_dbg2(m, t)),
    ] {
        let os = conv_qcnn_ir::output_size_sym(raw);
        let sliced = key_gen_ir::slice(raw, &[os.as_str()]);
        let (f, l) = both(&sliced, &os);
        assert_eq!(Chains::of(&f, &l).expect("outer chains").len(), 2);
        assert_eq!(certificates(&f, &l, tag).len(), 6);
    }

    // Dropping panic preconditions from Lifted::panics must fail lift-struct.
    let os0 = conv_qcnn_ir::output_size_sym(ir0);
    let wt0 = conv_qcnn_ir::weight_sym(ir0);
    let bs0 = conv_qcnn_ir::bias_sym(ir0);
    let (f_os, l_os) = both(ir0, &os0);
    let (f_wt, _) = both(ir0, &wt0);
    let (f_bs, _) = both(ir0, &bs0);
    let mut no_panics = l_os.clone();
    no_panics.panics.clear();
    assert!(
        lift_struct::certificate(&f_os, &no_panics, "no-panics")
            .expect_err("dropping panics must fail lift-struct")
            .contains("guarded panics")
    );

    // All 37 dual-reader near misses refused by name by BOTH readers.
    let misses = conv_qcnn_near::near_misses(ir0);
    assert_eq!(misses.len(), 37);
    let mut bad = Vec::new();
    for nm in &misses {
        match recant_lift::lift(&nm.ir, &nm.sym) {
            Ok(_) => bad.push(format!("lifter ACCEPTED `{}`", nm.what)),
            Err(e) => {
                let le = e.to_string();
                if !le.contains(nm.lifter) {
                    bad.push(format!(
                        "lifter `{}`: want `{}` got `{le}`",
                        nm.what, nm.lifter
                    ));
                }
            }
        }
        match llvm_ir::read(&nm.ir, &nm.sym) {
            Ok(_) => bad.push(format!("checker ACCEPTED `{}`", nm.what)),
            Err(ce) => {
                if !ce.contains(nm.checker) {
                    bad.push(format!(
                        "checker `{}`: want `{}` got `{ce}`",
                        nm.what, nm.checker
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "near-miss mismatches:\n{}", bad.join("\n"));

    // All 11 semantic IR mutants + 2 panic-guard mutants refused by lift-struct.
    for m in conv_qcnn_ir::mutants(ir0)
        .into_iter()
        .chain(conv_qcnn_ir::panic_guard_mutants(ir0))
    {
        let f_ref = match m.target {
            TargetFn::OutputSize => &f_os,
            TargetFn::Weight => &f_wt,
            TargetFn::Bias => &f_bs,
        };
        let l_mut = recant_lift::lift(&m.ir, &m.sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        lift_struct::certificate(f_ref, &l_mut, m.what)
            .expect_err(&format!("mutant `{}` must fail lift-struct", m.what));
    }
}

fn prove_in(cache: &Cache, c: &Certificate) -> Verdict {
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

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn conv_qcnn_proves_cold_and_refutes_mutants_with_z3() {
    let t0 = Instant::now();
    let tmp = TempCache::new("conv-qcnn");
    assert_eq!(tmp.count(), 0, "cold cache starts empty");
    let cache = tmp.cache();
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());

    let mut proved = 0usize;
    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        let os = conv_qcnn_ir::output_size_sym(ir);
        let wt = conv_qcnn_ir::weight_sym(ir);
        let bs = conv_qcnn_ir::bias_sym(ir);
        for (kind, sym) in [
            ("Conv2dParams::output_size", os.as_str()),
            ("qcnn::weight", wt.as_str()),
            ("qcnn::bias", bs.as_str()),
        ] {
            let label = format!("{tag} {kind}");
            let (f, l) = both(ir, sym);
            for (cname, c) in certificates(&f, &l, &label) {
                let v = prove_in(&cache, &c);
                println!(
                    "PROVED {label} {cname} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
                    c.query.len(),
                    c.lemmas.len(),
                    v.outcome,
                    v.secs,
                    v.rlimit
                );
                assert_eq!(v.outcome, Outcome::Proved, "{label} {cname}");
                proved += 1;
            }
        }
    }
    assert_eq!(proved, 32, "32 top-level proofs across dbg0 and dbg2");
    let after_proofs = tmp.count();
    assert!(after_proofs > 0, "cold cache populated");
    println!("COLD_CACHE_PROOFS: 0 -> {after_proofs}");

    // Live Z3 refutation of dropping each of output_size's 3 panic preconditions.
    let os0 = conv_qcnn_ir::output_size_sym(ir0);
    let wt0 = conv_qcnn_ir::weight_sym(ir0);
    let bs0 = conv_qcnn_ir::bias_sym(ir0);
    let (f_os, l_os) = both(ir0, &os0);
    let (f_wt, l_wt) = both(ir0, &wt0);
    let (f_bs, l_bs) = both(ir0, &bs0);

    let c_os_lift =
        cert_lift::lift(&f_os, &l_os.checked().expect("c"), &Io::of(&l_os), "os").expect("os lift");
    let c_os_sim = sim_lift::lift(&f_os, &l_os, "os").expect("os sim");
    for (tag, cert, p_pat, d_pat) in [
        (
            "lift",
            &c_os_lift,
            ":named pre_panic_",
            ":named pre_divide_",
        ),
        (
            "lift-sim",
            &c_os_sim,
            ":named pre_e_panic_",
            ":named pre_e_divide_",
        ),
    ] {
        let panics = named_asserts(&cert.query, p_pat);
        let divs = named_asserts(&cert.query, d_pat);
        assert_eq!((panics.len(), divs.len()), (3, 2));
        // Panic 0 (`ph >= kh && pw >= kw`): standalone guarded panic precondition.
        let mut d0 = cert.clone();
        d0.query = drop_asserts(&cert.query, &[panics[0].as_str()]);
        assert_refuted(
            &prove_in(&cache, &d0),
            &format!("output_size dropped {} {tag}", panics[0]),
        );
        // Panics 1 & 2 (`stride[0] != 0`, `stride[1] != 0`): drop with matching udiv!=0 guard.
        for (p, d) in [
            (panics[1].as_str(), divs[0].as_str()),
            (panics[2].as_str(), divs[1].as_str()),
        ] {
            let mut dropped = cert.clone();
            dropped.query = drop_asserts(&cert.query, &[p, d]);
            assert_refuted(
                &prove_in(&cache, &dropped),
                &format!("output_size dropped {p}+{d} {tag}"),
            );
        }
    }

    // Live Z3 refutation of all 11 semantic IR mutants on BOTH lift and lift-sim.
    for m in conv_qcnn_ir::mutants(ir0) {
        let f_ref = match m.target {
            TargetFn::OutputSize => &f_os,
            TargetFn::Weight => &f_wt,
            TargetFn::Bias => &f_bs,
        };
        let l_mut = recant_lift::lift(&m.ir, &m.sym).expect("mutant lifts");
        let err = lift_struct::certificate(f_ref, &l_mut, m.what).unwrap_err();
        println!("REFUSED lift-struct mutant `{}`: {err}", m.what);
        let c_mut = l_mut.checked().expect("mutant checked");
        let lc = cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).expect("lift");
        assert_refuted(&prove_in(&cache, &lc), &format!("mutant `{}` lift", m.what));
        let sc = sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim");
        assert_refuted(
            &prove_in(&cache, &sc),
            &format!("mutant `{}` lift-sim", m.what),
        );
    }

    // Live Z3 structural refusal + word-level refutation of compiled PISA-T mutants.
    {
        let (run_w, mut bad_w) = compile_checked(&l_os);
        let desc_w = mutate_one_pisa_instr(&mut bad_w);
        let err_w = sim_backend::backend(&run_w, &bad_w, "output_size wrapped pisa mutant")
            .expect_err("backend-sim must refuse mutated wrapped output_size PISA-T");
        println!(
            "REFUSED Conv2dParams::output_size (wrapped) PISA-T mutant ({desc_w}) by backend-sim: {err_w}"
        );
        let bc =
            recant_smt::backend_cert::backend(&run_w, &bad_w, "output_size wrapped pisa mutant")
                .expect("backend_cert builds");
        assert_refuted(
            &prove_in(&cache, &bc),
            &format!("Conv2dParams::output_size (wrapped) PISA-T mutant ({desc_w}) backend"),
        );

        let c_os = l_os.checked().expect("output_size scalar checked");
        let mut bad_s = recant_backend::compile(&c_os).expect("output_size scalar compiles");
        let desc_s = mutate_one_pisa_instr(&mut bad_s);
        let err_s = sim_backend::backend(&c_os, &bad_s, "output_size scalar pisa mutant")
            .expect_err("backend-sim must refuse mutated scalar output_size PISA-T");
        println!(
            "REFUSED Conv2dParams::output_size (scalar) PISA-T mutant ({desc_s}) by backend-sim: {err_s}"
        );
        let bw_s = sim_backend::backend_words(&c_os, &bad_s, "output_size scalar pisa mutant")
            .expect("backend_words builds");
        assert_refuted(
            &prove_in(&cache, &bw_s),
            &format!("Conv2dParams::output_size (scalar) PISA-T mutant ({desc_s}) backend_words"),
        );
    }
    for (kind, l) in [("qcnn::weight", &l_wt), ("qcnn::bias", &l_bs)] {
        let (run, mut bad_pisa) = compile_checked(l);
        let desc = mutate_one_pisa_instr(&mut bad_pisa);
        let err = sim_backend::backend(&run, &bad_pisa, "pisa mutant")
            .expect_err("backend-sim must refuse mutated PISA-T");
        println!("REFUSED {kind} PISA-T mutant ({desc}) by backend-sim: {err}");
        let bw = sim_backend::backend_words(&run, &bad_pisa, "pisa mutant")
            .expect("backend_words builds");
        assert_refuted(
            &prove_in(&cache, &bw),
            &format!("{kind} PISA-T mutant ({desc}) backend_words"),
        );
    }

    let total_entries = tmp.count();
    println!(
        "COLD_CACHE_TOTAL: 0 -> {after_proofs} -> {total_entries}, TOTAL_Z3_SECS: {:.2}",
        t0.elapsed().as_secs_f64()
    );
}
