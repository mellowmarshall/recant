//! Independent checker, dual-reader parity, near-miss refusal, semantic mutant
//! refutation, narrow-word precondition refutation, PISA-T mutant refutation,
//! and cold Z3 5.3.3 proof suite for untouched production
//! `recant_workloads::pid::PidQ15::integrator`, `PidQ15::reset`, and
//! `recant_workloads::quant::Activation::relu` (#1603).

use crate::pid_quant_ret_ir::{self, COMPUTED_RET_I64_SYM, TargetFn};
use crate::pid_quant_ret_near::{self, Mode};
use crate::support::z3;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Claim, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::sim_backend::{self, Fallbacks};
use recant_smt::{lift_mem, lift_struct, llvm_two64, sim_lift, solver};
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
    pid_quant_ret_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    pid_quant_ret_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str) -> (Func, Lifted) {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("checker ({sym}): {e}"));
    let l = recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("lifter ({sym}): {e}"));
    (f, l)
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(
        (&a.name, &a.query, a.lemmas.len()),
        (&b.name, &b.query, b.lemmas.len())
    );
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
            sim_backend::fallbacks(&run, &pisa, back).expect("fb"),
            Fallbacks::default(),
            "{label}"
        );
    }
    let bwd = sim_backend::backward_fallbacks(&run, &pisa).expect("bwd fb");
    assert_eq!(
        (bwd.spans, bwd.paths, bwd.links, bwd.transfers, bwd.exchs),
        (0, 0, 0, 0, 0),
        "{label}"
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
        let (rep, desc) = match recant_emu::encoding::decode(*word) {
            Instr::Addi { d, imm } if imm != 0 => (
                Instr::Addi {
                    d,
                    imm: imm.wrapping_add(1),
                },
                format!("Addi {d:?}"),
            ),
            Instr::Xori { d, imm } if imm != 0 => {
                (Instr::Xori { d, imm: imm ^ 1 }, format!("Xori {d:?}"))
            }
            Instr::Xor { d, s } if d != s => {
                (Instr::Xor { d, s: d }, format!("Xor {d:?} {s:?}->{d:?}"))
            }
            Instr::Mxor { d, a } => (Instr::Exch { d, a }, format!("Mxor->Exch {d:?} {a:?}")),
            Instr::Exch { d, a } => (Instr::Mxor { d, a }, format!("Exch->Mxor {d:?} {a:?}")),
            _ => continue,
        };
        *word = recant_emu::encoding::encode(rep);
        return desc;
    }
    panic!("no mutable PISA-T instruction found")
}

fn drop_narrow_i8_input_pre(query: &str, param: &str) -> String {
    let decl = format!("(declare-const {param} (_ BitVec 8))");
    let zext_pat = format!("((_ zero_extend 24) {param})");
    let raw = format!("raw_{param}");
    let (mut out, mut replaced) = (Vec::new(), 0usize);
    for line in query.lines() {
        if line.trim_start().starts_with("(define-fun ") && line.contains(&zext_pat) {
            out.push(line.replace(&zext_pat, &raw));
            replaced += 1;
        } else {
            out.push(line.to_string());
        }
        if line.contains(&decl) {
            out.push(format!("(declare-const {raw} (_ BitVec 32))"));
            out.push(format!("(assert (= ((_ extract 7 0) {raw}) {param}))"));
        }
    }
    assert!(
        replaced >= 2,
        "expected >= 2 `{zext_pat}` R-MIR uses, got {replaced}"
    );
    out.join("\n") + "\n"
}

fn mem_cert(name: String, query: String, inputs: Vec<String>) -> Certificate {
    Certificate {
        lemmas: Vec::new(),
        claim: Claim::LiftMem,
        name,
        query,
        inputs,
        refine: None,
    }
}

fn reset_pre_word_bridge_cert(lift_mem_query: &str, drop_pre_word_2: bool) -> Certificate {
    let tag = ":named pre_word_2)";
    assert!(
        lift_mem_query.contains(tag),
        "reset lift-mem must carry pre_word_2"
    );
    let (_, claim_part) = lift_mem_query.split_once("(reset)").expect("two-check");
    let (mut base, mut dropped) = (Vec::new(), 0usize);
    for line in claim_part.lines() {
        let trim = line.trim();
        if trim == "(check-sat)" || trim.contains(":named lift_mem_differs)") {
            continue;
        }
        if drop_pre_word_2 && trim.contains(tag) {
            dropped += 1;
            base.push("(assert true)");
        } else {
            base.push(line);
        }
    }
    assert_eq!(dropped, usize::from(drop_pre_word_2));
    let body = base.join("\n");
    let name = if drop_pre_word_2 {
        "reset dropped pre_word_2"
    } else {
        "reset with pre_word_2"
    };
    let q = format!(
        "{body}\n(check-sat)\n(reset)\n{body}\n(assert (! (not (bvult word_2 (_ bv65536 32))) :named bridge_differs))\n(check-sat)\n"
    );
    mem_cert(name.into(), q, vec!["word_2".into()])
}

fn shift_lift_mem_spec_addr(cert: &Certificate, from: &str, to: &str, name: &str) -> Certificate {
    let (pre_part, claim_part) = cert.query.split_once("(reset)").expect("two-check");
    let (needle, repl) = (format!("(select m {from})"), format!("(select m {to})"));
    let mut hits = 0usize;
    let patched: Vec<String> = claim_part
        .lines()
        .map(|l| {
            if l.contains(":named lift_mem_differs") && l.contains(&needle) {
                hits += 1;
                l.replace(&needle, &repl)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert_eq!(hits, 1, "`{needle}` not found in lift_mem_differs");
    mem_cert(
        name.into(),
        format!("{pre_part}(reset){}\n", patched.join("\n")),
        cert.inputs.clone(),
    )
}

type Spec = (&'static str, String, &'static [u32], &'static [u32], usize);

fn prod_specs(ir: &str) -> [Spec; 3] {
    let i = pid_quant_ret_ir::integrator_sym(ir);
    let r = pid_quant_ret_ir::reset_sym(ir);
    let q = pid_quant_ret_ir::relu_sym(ir);
    [
        ("PidQ15::integrator", i, &[32, 32], &[32, 32], 6),
        ("PidQ15::reset", r, &[32, 32, 16], &[32, 32, 16], 6),
        ("Activation::relu", q, &[8], &[8, 8], 5),
    ]
}

fn check_refused(
    bad: &mut Vec<String>,
    who: &str,
    what: &str,
    res: Result<(), String>,
    want: &str,
    enforce: bool,
) {
    match res {
        Ok(()) => bad.push(format!("{who} ACCEPTED `{what}`")),
        Err(e) if enforce && !e.contains(want) => {
            bad.push(format!("{who} `{what}`: want `{want}` got `{e}`"))
        }
        Err(_) => {}
    }
}

#[test]
fn pid_quant_ret_readers_agree_refuse_near_misses_and_build_certs() {
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let mut total_certs = 0usize;

    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        for (kind, sym, want_in, want_out, want_n) in prod_specs(ir) {
            let label = format!("{tag} {kind}");
            let (f, l) = both(ir, &sym);
            let f_in: Vec<u32> = f.params.iter().map(|p| p.width).collect();
            assert_eq!(
                (&f_in[..], &l.inputs[..]),
                (want_in, want_in),
                "{label} inputs"
            );
            assert_eq!(
                (&f.rets[..], &l.out_widths[..]),
                (want_out, want_out),
                "{label} outputs"
            );
            let certs = certificates(&f, &l, &label);
            assert_eq!(certs.len(), want_n, "{label} cert count");
            if kind == "PidQ15::reset" {
                let (_, mc) = certs
                    .iter()
                    .find(|(k, _)| *k == "lift-mem")
                    .expect("lift-mem");
                assert!(
                    mc.query.contains(":named pre_word_2)"),
                    "{label}: pre_word_2"
                );
            }
            total_certs += certs.len();
        }
        let rel_s = pid_quant_ret_ir::relu_sym(ir);
        let (f_real, _) = both(ir, &rel_s);
        let (f_cb, l_cb) = both(&pid_quant_ret_ir::relu_const_base_ir(ir), &rel_s);
        assert_eq!(f_real.rets, f_cb.rets, "{tag} const-base rets");
        assert_eq!(certificates(&f_cb, &l_cb, "relu-const-base").len(), 5);
    }

    let (f_add, l_add) = both(
        pid_quant_ret_ir::computed_ret_i64_ir(),
        COMPUTED_RET_I64_SYM,
    );
    assert_eq!(
        (&f_add.rets[..], &l_add.out_widths[..]),
        (&[32, 32][..], &[32, 32][..])
    );
    let add_certs = certificates(&f_add, &l_add, "computed add_i64_ret");
    assert_eq!(add_certs.len(), 5);
    assert!(
        add_certs[1]
            .1
            .lemmas
            .iter()
            .any(|lm| lm.name.contains("two-word add"))
    );
    total_certs += add_certs.len();
    assert_eq!(
        total_certs, 39,
        "12 integrator + 12 reset + 10 relu + 5 add_i64_ret"
    );

    let misses = pid_quant_ret_near::near_misses(ir0);
    assert_eq!(misses.len(), 36);
    let mut bad = Vec::new();
    for nm in &misses {
        let w = nm.mode == Mode::Whole;
        let le = recant_lift::lift(&nm.ir, &nm.sym)
            .map(|_| ())
            .map_err(|e| e.to_string());
        let ce = llvm_ir::read(&nm.ir, &nm.sym).map(|_| ());
        check_refused(&mut bad, "lifter", nm.what, le, nm.lifter, w);
        check_refused(&mut bad, "checker", nm.what, ce, nm.checker, w);
        if !w {
            let te = recant_lift::two64::read(&nm.ir, &nm.sym)
                .map(|_| ())
                .map_err(|e| e.to_string());
            let c2 = llvm_two64::read(&nm.ir, &nm.sym).map(|_| ());
            check_refused(&mut bad, "two64", nm.what, te, nm.lifter, true);
            check_refused(&mut bad, "llvm_two64", nm.what, c2, nm.checker, true);
        }
    }
    assert!(bad.is_empty(), "near-miss mismatches:\n{}", bad.join("\n"));

    let (f_int, _) = both(ir0, &pid_quant_ret_ir::integrator_sym(ir0));
    let (f_rst, _) = both(ir0, &pid_quant_ret_ir::reset_sym(ir0));
    let (f_rel, _) = both(ir0, &pid_quant_ret_ir::relu_sym(ir0));
    for m in pid_quant_ret_ir::mutants(ir0) {
        let f_ref = match m.target {
            TargetFn::Integrator => &f_int,
            TargetFn::Reset => &f_rst,
            TargetFn::Relu => &f_rel,
        };
        let l_mut =
            recant_lift::lift(&m.ir, &m.sym).unwrap_or_else(|e| panic!("mutant `{}`: {e}", m.what));
        if m.mem_offset {
            lift_mem::wrapper(f_ref, &l_mut, m.what).expect_err(m.what);
        } else {
            lift_struct::certificate(f_ref, &l_mut, m.what).expect_err(m.what);
        }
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
fn pid_quant_ret_proves_cold_and_refutes_mutants_with_z3() {
    let t0 = Instant::now();
    let tmp = TempCache::new("pid-quant-ret");
    assert_eq!(tmp.count(), 0, "cold cache starts empty");
    let cache = tmp.cache();
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());

    let mut proved = 0usize;
    let mut prove_set = |label: &str, f: &Func, l: &Lifted| {
        for (cname, c) in certificates(f, l, label) {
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
    };
    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        for (kind, sym, ..) in prod_specs(ir) {
            let (f, l) = both(ir, &sym);
            prove_set(&format!("{tag} {kind}"), &f, &l);
        }
    }
    let (f_add, l_add) = both(
        pid_quant_ret_ir::computed_ret_i64_ir(),
        COMPUTED_RET_I64_SYM,
    );
    prove_set("computed add_i64_ret", &f_add, &l_add);
    assert_eq!(proved, 39, "39 top-level cold Z3 proofs");
    let after_proofs = tmp.count();
    assert!(after_proofs > 0, "cold cache populated");
    println!("COLD_CACHE_PROOFS: 0 -> {after_proofs}");

    let (f_int, l_int) = both(ir0, &pid_quant_ret_ir::integrator_sym(ir0));
    let (f_rst, l_rst) = both(ir0, &pid_quant_ret_ir::reset_sym(ir0));
    let (f_rel, l_rel) = both(ir0, &pid_quant_ret_ir::relu_sym(ir0));
    let c_int_mem = lift_mem::wrapper(&f_int, &l_int, "int mem").expect("int lift-mem");
    let c_rst_mem = lift_mem::wrapper(&f_rst, &l_rst, "rst mem").expect("rst lift-mem");

    let mut refutations = 0usize;
    for m in pid_quant_ret_ir::mutants(ir0) {
        let f_ref = match m.target {
            TargetFn::Integrator => &f_int,
            TargetFn::Reset => &f_rst,
            TargetFn::Relu => &f_rel,
        };
        let l_mut = recant_lift::lift(&m.ir, &m.sym).expect("mutant lifts");
        if m.mem_offset {
            let err = lift_mem::wrapper(f_ref, &l_mut, m.what).unwrap_err();
            println!("REFUSED lift-mem offset mutant `{}`: {err}", m.what);
            let shifted = match m.target {
                TargetFn::Integrator => {
                    shift_lift_mem_spec_addr(&c_int_mem, "(_ bv0 32)", "(_ bv2 32)", m.what)
                }
                TargetFn::Reset => {
                    shift_lift_mem_spec_addr(&c_rst_mem, "(_ bv12 32)", "(_ bv13 32)", m.what)
                }
                TargetFn::Relu => unreachable!(),
            };
            assert_refuted(
                &prove_in(&cache, &shifted),
                &format!("offset mutant `{}` lift-mem", m.what),
            );
            refutations += 1;
        } else {
            let err = lift_struct::certificate(f_ref, &l_mut, m.what).unwrap_err();
            println!("REFUSED lift-struct mutant `{}`: {err}", m.what);
            let lc = cert_lift::lift(f_ref, &l_mut.checked().expect("c"), &Io::of(&l_mut), m.what)
                .expect("lift");
            assert_refuted(&prove_in(&cache, &lc), &format!("mutant `{}` lift", m.what));
            let sc = sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim");
            assert_refuted(
                &prove_in(&cache, &sc),
                &format!("mutant `{}` lift-sim", m.what),
            );
            refutations += 2;
        }
    }

    assert_eq!(
        prove_in(&cache, &reset_pre_word_bridge_cert(&c_rst_mem.query, false)).outcome,
        Outcome::Proved
    );
    assert_refuted(
        &prove_in(&cache, &reset_pre_word_bridge_cert(&c_rst_mem.query, true)),
        "PidQ15::reset dropped pre_word_2 narrow-word bridge",
    );
    let mut rel_lift = cert_lift::lift(
        &f_rel,
        &l_rel.checked().expect("c"),
        &Io::of(&l_rel),
        "relu",
    )
    .expect("lift");
    rel_lift.query = drop_narrow_i8_input_pre(&rel_lift.query, "p0");
    assert_refuted(
        &prove_in(&cache, &rel_lift),
        "Activation::relu dropped narrow i8 precondition (lift)",
    );
    let mut rel_sim = sim_lift::lift(&f_rel, &l_rel, "relu").expect("sim");
    rel_sim.query = drop_narrow_i8_input_pre(&rel_sim.query, "e_p0");
    assert_refuted(
        &prove_in(&cache, &rel_sim),
        "Activation::relu dropped narrow i8 precondition (lift-sim)",
    );
    refutations += 3;

    for (kind, l) in [
        ("PidQ15::integrator", &l_int),
        ("PidQ15::reset", &l_rst),
        ("Activation::relu", &l_rel),
    ] {
        let (run, mut bad_pisa) = compile_checked(l);
        let desc = mutate_one_pisa_instr(&mut bad_pisa);
        let err =
            sim_backend::backend(&run, &bad_pisa, "pisa mutant").expect_err("backend-sim refuses");
        println!("REFUSED {kind} PISA-T mutant ({desc}) by backend-sim: {err}");
        let bw = sim_backend::backend_words(&run, &bad_pisa, "pisa mutant").expect("backend_words");
        assert_refuted(
            &prove_in(&cache, &bw),
            &format!("{kind} PISA-T mutant ({desc}) backend_words"),
        );
        refutations += 1;
    }

    let total_entries = tmp.count();
    println!(
        "COLD_CACHE_TOTAL: 0 -> {after_proofs} -> {total_entries}, PROVED: {proved}, REFUTED: {refutations}, TOTAL_Z3_SECS: {:.2}",
        t0.elapsed().as_secs_f64()
    );
}
