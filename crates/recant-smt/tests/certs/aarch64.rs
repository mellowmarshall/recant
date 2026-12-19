//! Independent checker, dual-reader parity, negative refusal, and cold Z3
//! proof suite for `aarch64-unknown-linux-gnu` across `recant-workloads`
//! kernels (#1129).

#[path = "../../../recant-lift/tests/support/aarch64_ir.rs"]
mod aarch64_ir;

use crate::key_gen::key_gen_ir;
use crate::support::z3;
use aarch64_ir::{KERNELS, compile_workloads, find_symbol, target_refusals};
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

struct TempCache(PathBuf);

impl TempCache {
    fn new(tag: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cold-aarch64-{tag}-{}", std::process::id()));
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

fn ir_for(debuginfo: u8) -> &'static str {
    static D0: recant_meter::Once<String> = recant_meter::Once::new();
    static D2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = if debuginfo == 0 { &D0 } else { &D2 };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debuginfo,
        )
    })
}

fn both_for(ir: &str, module: &str, func: &str) -> (Func, Lifted) {
    let sym = find_symbol(ir, module, func);
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let f =
        llvm_ir::read(&sliced, &sym).unwrap_or_else(|e| panic!("checker {module}::{func}: {e}"));
    let l =
        recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("lifter {module}::{func}: {e}"));
    (f, l)
}

fn certs_for(ir: &str, module: &str, func: &str, with_sim: bool) -> Vec<Certificate> {
    let (f, l) = both_for(ir, module, func);
    let name = format!("aarch64 {module}::{func}");
    lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("structural {module}::{func}: {e}"));
    let mut out = Vec::new();
    if let Some(w) = &l.memory {
        let c_mem = wf::check(&w.module).expect("wrapped checked");
        let p = compile_mem(&c_mem, w.msize()).expect("compiles");
        out.push(lift_mem::wrapper(&f, &l, &name).expect("lift-mem"));
        out.push(lift_struct::certificate(&f, &l, &name).expect("lift-struct"));
        out.push(sim_backend::backend(&c_mem, &p, &name).expect("backend-sim"));
        out.push(backend_cert::backend_back(&p, &name).expect("backend-back"));
        out.push(
            sim_backend::backend_back(&c_mem, &p, &format!("{name} back"))
                .expect("backend-back-sim"),
        );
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
fn aarch64_readers_agree_and_refuse_bad_ir() {
    assert_eq!(
        Target::of(
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32"
        ),
        Some(Target::Aarch64)
    );
    assert_eq!(Target::Aarch64.triples(), &["aarch64-unknown-linux-gnu"]);
    assert_eq!(Target::Aarch64.bits(), 64);

    for dbg in [0u8, 2] {
        let ir = ir_for(dbg);
        for (m, k) in KERNELS {
            let with_sim = matches!(
                (m, k),
                ("crc32", "update_byte") | ("wavelet", "haar_step_int") | ("sha256", "round")
            );
            let certs = certs_for(ir, m, k, with_sim);
            assert!(certs.len() >= 4, "d{dbg} {m}::{k}");
        }
    }

    let ir = ir_for(0);
    let iir_sym = find_symbol(ir, "iir", "CascadeQ14::push");
    let iir_sliced = key_gen_ir::slice(ir, &[iir_sym.as_str()]);
    assert!(recant_lift::lift(&iir_sliced, &iir_sym).is_err());
    assert!(llvm_ir::read(&iir_sliced, &iir_sym).is_err());

    let crc = find_symbol(ir, "crc32", "update_byte");
    let pid = find_symbol(ir, "pid", "PidQ15::step");
    for (what, sym, mutated) in target_refusals(ir, &crc, &pid) {
        assert!(
            recant_lift::lift(&mutated, &sym).is_err(),
            "expected lifter refusal for {what}"
        );
        assert!(
            llvm_ir::read(&mutated, &sym).is_err(),
            "expected checker refusal for {what}"
        );
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn aarch64_certificates_prove_with_z3() {
    let s = z3();
    let cache = TempCache::new("all");
    let c = cache.cache();
    let ir = ir_for(0);
    for (m, k) in KERNELS {
        let with_sim = matches!(
            (m, k),
            ("crc32", "update_byte") | ("wavelet", "haar_step_int") | ("sha256", "round")
        );
        for certificate in certs_for(ir, m, k, with_sim) {
            let v =
                cert::prove_in(&s, &c, &certificate, solver::ATTEMPT_RLIMIT).unwrap_or_else(|e| {
                    panic!(
                        "aarch64 {m}::{k} {:?} {}: {e}",
                        certificate.claim, certificate.name
                    )
                });
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "aarch64 {m}::{k} {:?} {}: {:?}",
                certificate.claim,
                certificate.name,
                v.outcome
            );
        }
    }
}
