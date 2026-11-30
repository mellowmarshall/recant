//! Real-IR certificates, near-misses, and Z3 proofs for the 6 new beachhead
//! kernels completing 12/12 workload coverage (#654):
//!
//! - `poly1305::carry` (two-word `i64` `lshr` + `and` + `mul`, `&mut [u64; 5]`)
//! - `wavelet::haar_step_int`, `wavelet::d4_step1_int`, `wavelet::d4_predict_int`
//! - `sha256::schedule_step`, `sha256::round` (`&mut [u32; 8]`)

#[path = "../../../recant-lift/tests/support/beachhead_12_ir.rs"]
pub(crate) mod beachhead_12_ir;

use crate::support::{prove, z3};
use beachhead_12_ir::{carry_near_misses, compile_workloads, find_symbol};
use recant_backend::{compile, compile_mem};
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::lift_mem;
use recant_smt::lift_struct;
use recant_smt::lift_two64;
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64;
use recant_smt::sim_backend;

pub(crate) fn ir_rv32(debuginfo: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &IR0,
        _ => &IR2,
    };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debuginfo,
        )
    })
}

pub(crate) fn both(ir: &str, module: &str, func: &str) -> (String, Func, Lifted) {
    let sym = find_symbol(ir, module, func);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker {module}::{func}: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter {module}::{func}: {e}"));
    (sym, f, l)
}

fn kernel_certs(ir: &str, module: &str, func: &str) -> Vec<Certificate> {
    let (_sym, f, l) = both(ir, module, func);
    let name = format!("{module}::{func}");
    if let Some(w) = &l.memory {
        let c_mem = wf::check(&w.module).expect("wrapped checked");
        let p = compile_mem(&c_mem, w.msize()).expect("compiles");
        vec![
            lift_mem::wrapper(&f, &l, &name).expect("lift-mem"),
            lift_struct::certificate(&f, &l, &name).expect("lift-struct"),
            sim_backend::backend(&c_mem, &p, &name).expect("backend-sim"),
            backend_cert::backend_back(&p, &name).expect("backend-back"),
            sim_backend::backend_back(&c_mem, &p, &format!("{name} back"))
                .expect("backend-back-sim"),
        ]
    } else {
        let c = l.checked().expect("checked");
        let p = compile(&c).expect("compiles");
        vec![
            lift_struct::certificate(&f, &l, &name).expect("lift-struct"),
            sim_backend::backend(&c, &p, &name).expect("backend-sim"),
            backend_cert::backend_back(&p, &name).expect("backend-back"),
            sim_backend::backend_back(&c, &p, &format!("{name} back")).expect("backend-back-sim"),
        ]
    }
}

const KERNELS: &[(&str, &str)] = &[
    ("poly1305", "carry"),
    ("wavelet", "haar_step_int"),
    ("wavelet", "d4_step1_int"),
    ("wavelet", "d4_predict_int"),
    ("sha256", "schedule_step"),
    ("sha256", "round"),
];

/// Fast Tier 1 check: `poly1305::carry` reads cleanly in both readers, emits
/// the new `lshr` and `and` two-word rule lemmas, and refuses all 4 single-line
/// `poly1305::carry` near-misses by name.
#[test]
fn beachhead_12_two64_lemmas_and_near_misses() {
    let ir = ir_rv32(0);

    // Confirm the two new two-word group lemmas (`lshr` and `and`) appear on `poly1305::carry`.
    let (_sym, f, _l) = both(ir, "poly1305", "carry");
    let lemmas = lift_two64::lemmas(&f).expect("two64 lemmas");
    for rule in [
        "lift-rule two-word lshr",
        "lift-rule two-word and",
        "lift-rule two-word add",
        "lift-rule two-word mul",
    ] {
        assert!(
            lemmas.iter().any(|c| c.name == rule),
            "missing {rule} in poly1305::carry two64 lemmas"
        );
    }

    let sym = find_symbol(ir, "poly1305", "carry");
    let nms = carry_near_misses(ir);
    assert_eq!(nms.len(), 4);
    for nm in nms {
        let err = llvm_two64::read(&nm.ir, &sym)
            .expect_err(&format!("expected checker two64 refusal for `{}`", nm.what));
        assert!(
            err.contains(nm.checker),
            "{}: expected {:?} in checker refusal {:?}",
            nm.what,
            nm.checker,
            err
        );
        llvm_ir::read(&nm.ir, &sym)
            .expect_err(&format!("expected llvm_ir::read refusal for `{}`", nm.what));
    }
}

/// Budgeted Tier 2 check: all 6 new beachhead kernels read cleanly in both
/// readers and build deterministic end-to-end certificates.
#[test]
#[ignore = "tier2"]
fn tier2_beachhead_12_builds_all_certificates() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir_rv32(0);
    for &(m, k) in KERNELS {
        let a = kernel_certs(ir, m, k);
        let b = kernel_certs(ir, m, k);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.query, y.query, "{m}::{k} {:?} {}", x.claim, x.name);
        }
    }
}

/// End-to-end Z3 proofs for all 6 new beachhead kernels, plus Z3 refutation
/// of corrupted `lshr` and `and` two-word group decompositions.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn beachhead_12_certificates_prove_with_z3() {
    let s = z3();
    let ir = ir_rv32(0);
    for &(m, k) in KERNELS {
        for cert in kernel_certs(ir, m, k) {
            let v = prove(&s, &cert)
                .unwrap_or_else(|e| panic!("{m}::{k} {:?} {}: {e}", cert.claim, cert.name));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{m}::{k} {:?} {}: {:?}",
                cert.claim,
                cert.name,
                v.outcome
            );
        }
    }

    // Corrupt both new two-word groups (`lshr` and `and`) and verify Z3 refutes them.
    let (_sym, f, _l) = both(ir_rv32(0), "poly1305", "carry");

    // 1. `lshr i64`: corrupt cross-word shift `32 - k` by 1.
    let mut bad_lshr = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "lshr"))
        .expect("lshr group")
        .clone();
    for w in &mut bad_lshr.words {
        if let Kind::Bin {
            op, b: Arg::Int(k), ..
        } = &mut w.kind
            && op == "shl"
        {
            *k -= 1;
        }
    }
    let out = prove(&s, &lift_two64::lemma(&bad_lshr).expect("bad lshr lemma"))
        .expect("solver runs on bad lshr")
        .outcome;
    assert!(
        matches!(out, Outcome::Refuted(_)),
        "corrupted lshr group must be refuted, got {out:?}"
    );

    // 2. `and i64`: corrupt high-word `and` to `xor`.
    let mut bad_and = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "and"))
        .expect("and group")
        .clone();
    if let Kind::Bin { op, .. } = &mut bad_and.words[1].kind {
        *op = "xor".into();
    }
    let out = prove(&s, &lift_two64::lemma(&bad_and).expect("bad and lemma"))
        .expect("solver runs on bad and")
        .outcome;
    assert!(
        matches!(out, Outcome::Refuted(_)),
        "corrupted and group must be refuted, got {out:?}"
    );
}
