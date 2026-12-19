//! Independent checker, dual-reader parity, negative refusal, and cold Z3
//! proof suite for `thumbv7em-none-eabihf` and `thumbv7em-none-eabi` across
//! `recant-workloads` kernels (#2249).

#[path = "../../../recant-lift/tests/support/thumbv7em_ir.rs"]
mod thumbv7em_ir;

use crate::iir_push_ir;
use crate::key_gen::key_gen_ir;
use crate::support::z3;
use recant_backend::{compile, compile_mem};
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_target::Target;
use recant_smt::solver;
use recant_smt::{backend_cert, lift_mem, lift_struct, sim_backend, sim_lift};
use std::path::{Path, PathBuf};
use thumbv7em_ir::{KERNELS, TARGETS, compile_workloads, find_symbol, target_refusals};

struct TempCache(PathBuf);

impl TempCache {
    fn new(tag: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cold-thumbv7em-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create cold cache dir");
        Self(dir)
    }

    fn cache(&self) -> Cache {
        Cache::at(&self.0, &solver::pin())
    }
}

impl Drop for TempCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ir_for(target: &str, debuginfo: u8) -> &'static str {
    static HF0: recant_meter::Once<String> = recant_meter::Once::new();
    static HF2: recant_meter::Once<String> = recant_meter::Once::new();
    static EI0: recant_meter::Once<String> = recant_meter::Once::new();
    static EI2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match (target, debuginfo) {
        ("thumbv7em-none-eabihf", 0) => &HF0,
        ("thumbv7em-none-eabihf", _) => &HF2,
        ("thumbv7em-none-eabi", 0) => &EI0,
        _ => &EI2,
    };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            target,
            debuginfo,
        )
    })
}

fn both_for(ir: &str, module: &str, func: &str) -> (Func, Lifted) {
    let sym = find_symbol(ir, module, func);
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    match (module, func) {
        ("fir", "filter_into") => {
            let caps = [("taps.0", 2u32), ("x.0", 3), ("y.0", 3)];
            let f = llvm_ir::read_with(&sliced, &sym, &caps)
                .unwrap_or_else(|e| panic!("checker {module}::{func}: {e}"));
            let l = recant_lift::lift_with(&sliced, &sym, &caps)
                .unwrap_or_else(|e| panic!("lifter {module}::{func}: {e}"));
            (f, l)
        }
        _ => {
            let f = llvm_ir::read(&sliced, &sym)
                .unwrap_or_else(|e| panic!("checker {module}::{func}: {e}"));
            let l = recant_lift::lift(&sliced, &sym)
                .unwrap_or_else(|e| panic!("lifter {module}::{func}: {e}"));
            (f, l)
        }
    }
}

fn certs_for(ir: &str, module: &str, func: &str, with_sim: bool) -> Vec<Certificate> {
    let (f, l) = both_for(ir, module, func);
    let name = format!("thumbv7em {module}::{func}");
    lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("structural {module}::{func}: {e}"));
    let mut out = Vec::new();
    let skip_backend = matches!((module, func), ("fir", "filter_into"));
    if let Some(w) = &l.memory {
        let c_mem = wf::check(&w.module).expect("wrapped checked");
        out.push(lift_mem::wrapper(&f, &l, &name).expect("lift-mem"));
        out.push(lift_struct::certificate(&f, &l, &name).expect("lift-struct"));
        if !skip_backend {
            let p = compile_mem(&c_mem, w.msize()).expect("compiles");
            out.push(sim_backend::backend(&c_mem, &p, &name).expect("backend-sim"));
            out.push(backend_cert::backend_back(&p, &name).expect("backend-back"));
            out.push(
                sim_backend::backend_back(&c_mem, &p, &format!("{name} back"))
                    .expect("backend-back-sim"),
            );
        }
    } else {
        let c = l.checked().expect("checked");
        let p = compile(&c).expect("compiles");
        out.push(lift_struct::certificate(&f, &l, &name).expect("lift-struct"));
        out.push(sim_backend::backend(&c, &p, &name).expect("backend-sim"));
        out.push(backend_cert::backend_back(&p, &name).expect("backend-back"));
        out.push(
            sim_backend::backend_back(&c, &p, &format!("{name} back")).expect("backend-back-sim"),
        );
    }
    if with_sim {
        out.push(sim_lift::lift(&f, &l, &name).expect("lift-sim"));
    }
    out
}

#[test]
fn thumbv7em_readers_agree_and_refuse_bad_ir() {
    assert_eq!(
        Target::of("e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64"),
        Some(Target::Thumbv7em)
    );
    assert_eq!(
        Target::Thumbv7em.triples(),
        &[
            "thumbv7em-unknown-none-eabihf",
            "thumbv7em-unknown-none-eabi",
        ]
    );
    assert_eq!(Target::Thumbv7em.bits(), 32);

    for target in TARGETS {
        for dbg in [0u8, 2] {
            let ir = ir_for(target, dbg);
            for (m, k) in KERNELS {
                let with_sim = matches!(
                    (m, k),
                    ("crc32", "update_byte") | ("wavelet", "haar_step_int") | ("sha256", "round")
                );
                let certs = certs_for(ir, m, k, with_sim);
                let min = if (m, k) == ("fir", "filter_into") {
                    2
                } else {
                    4
                };
                assert!(certs.len() >= min, "{target} d{dbg} {m}::{k}");
            }
        }
    }

    let ir = ir_for("thumbv7em-none-eabihf", 0);
    let iir_sym = iir_push_ir::push_sym(ir);
    let iir_sliced = key_gen_ir::slice(ir, &[iir_sym.as_str()]);
    let iir_info = iir_push_ir::inspect(&iir_sliced, &iir_sym);
    let ro = iir_info.ro_spec();
    let rw = iir_info.rw_spec();
    let iir_caps = [(&ro[..], 2u32), (&rw[..], 2)];
    assert!(recant_lift::lift_with(&iir_sliced, &iir_sym, &iir_caps).is_err());
    assert!(llvm_ir::read_with(&iir_sliced, &iir_sym, &iir_caps).is_err());

    let crc = find_symbol(ir, "crc32", "update_byte");
    let fir = find_symbol(ir, "fir", "filter_into");
    for (what, sym, mutated) in target_refusals(ir, &crc, &fir) {
        let lift_res = if sym == fir {
            recant_lift::lift_with(&mutated, &sym, &[("taps.0", 2), ("x.0", 3), ("y.0", 3)])
        } else {
            recant_lift::lift(&mutated, &sym)
        };
        let smt_res = if sym == fir {
            llvm_ir::read_with(&mutated, &sym, &[("taps.0", 2), ("x.0", 3), ("y.0", 3)])
        } else {
            llvm_ir::read(&mutated, &sym)
        };
        assert!(lift_res.is_err(), "expected lifter refusal for {what}");
        assert!(smt_res.is_err(), "expected checker refusal for {what}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn thumbv7em_certificates_prove_with_z3() {
    let s = z3();
    let cache = TempCache::new("all");
    let c = cache.cache();
    for target in TARGETS {
        let ir = ir_for(target, 0);
        for (m, k) in KERNELS {
            let with_sim = matches!(
                (m, k),
                ("crc32", "update_byte") | ("wavelet", "haar_step_int") | ("sha256", "round")
            );
            for certificate in certs_for(ir, m, k, with_sim) {
                let v = cert::prove_in(&s, &c, &certificate, solver::ATTEMPT_RLIMIT)
                    .unwrap_or_else(|e| {
                        panic!(
                            "{target} {m}::{k} {:?} {}: {e}",
                            certificate.claim, certificate.name
                        )
                    });
                assert!(
                    matches!(v.outcome, Outcome::Proved),
                    "{target} {m}::{k} {:?} {}: {:?}",
                    certificate.claim,
                    certificate.name,
                    v.outcome
                );
            }
        }
    }
}
