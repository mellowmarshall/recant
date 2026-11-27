//! Trusted-checker reading, full certificate suite, Z3 proofs, and real-IR
//! near-misses for `xcorr::fft_len` on RV32IM (#640):
//!
//! - `llvm.usub.sat.i32` (`lift-rule usub.sat`)
//! - `llvm.ctlz.i32(..., i1 false)` (`lift-rule ctlz`, 5-stage binary search)
//! - Certificates: `lift`, `lift-struct`, `lift-sim`, `backend`, `backend-sim`,
//!   `backend-back`, and `backend-back-sim` on `debuginfo=0` and `debuginfo=2`.
//! - Near-misses: 6 single-line real-IR edits refused by name in `llvm_ir::read`.

use crate::support::xcorr_ir::{XCORR_FFT_LEN_PATH, compile_workloads, near_misses};
use crate::support::{demangled, prove, z3};
use recant_backend::compile;
use recant_lift::Lifted;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_struct, sim_backend, sim_lift};

fn ir_rv32(debuginfo: u8) -> &'static str {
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

fn symbol_of(ir: &str, path: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

fn both(ir: &str, path: &str) -> (Func, Lifted) {
    let sym = symbol_of(ir, path);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("{path}: checker refused: {e}"));
    let l = recant_lift::lift(ir, path).unwrap_or_else(|e| panic!("{path}: lifter refused: {e}"));
    (f, l)
}

/// Build the full 7-certificate suite for `xcorr::fft_len`.
fn xcorr_certs(ir: &str) -> Vec<Certificate> {
    let (f, l) = both(ir, XCORR_FFT_LEN_PATH);
    let c = l.checked().expect("checked");
    let p = compile(&c).expect("compiles");
    vec![
        cert_lift::lift(&f, &c, &Io::of(&l), XCORR_FFT_LEN_PATH).expect("lift"),
        lift_struct::certificate(&f, &l, XCORR_FFT_LEN_PATH).expect("lift-struct"),
        sim_lift::lift(&f, &l, XCORR_FFT_LEN_PATH).expect("lift-sim"),
        backend_cert::backend(&c, &p, XCORR_FFT_LEN_PATH).expect("backend"),
        sim_backend::backend(&c, &p, XCORR_FFT_LEN_PATH).expect("backend-sim"),
        backend_cert::backend_back(&p, XCORR_FFT_LEN_PATH).expect("backend-back"),
        sim_backend::backend_back(&c, &p, &format!("{XCORR_FFT_LEN_PATH} back"))
            .expect("backend-back-sim"),
    ]
}

/// Tier 1 representative: `xcorr::fft_len` reads cleanly in the trusted
/// checker on `debuginfo=0` RV32IM IR and emits both `lift-rule usub.sat`
/// and `lift-rule ctlz` lemmas.
#[test]
fn xcorr_fft_len_builds_usub_sat_and_ctlz_lift_lemmas() {
    let ir = ir_rv32(0);
    let (f, l) = both(ir, XCORR_FFT_LEN_PATH);
    let st = lift_struct::certificate(&f, &l, XCORR_FFT_LEN_PATH).expect("lift-struct");
    assert!(
        st.lemmas.iter().any(|c| c.name == "lift-rule usub.sat"),
        "missing lift-rule usub.sat lemma; got: {:?}",
        st.lemmas.iter().map(|c| &c.name).collect::<Vec<_>>()
    );
    assert!(
        st.lemmas.iter().any(|c| c.name == "lift-rule ctlz"),
        "missing lift-rule ctlz lemma; got: {:?}",
        st.lemmas.iter().map(|c| &c.name).collect::<Vec<_>>()
    );
}

/// All 6 real-IR near-misses on `xcorr::fft_len` are refused by name in
/// `recant_smt::llvm_ir::read`.
#[test]
fn xcorr_fft_len_near_misses_are_refused_by_name() {
    let ir = ir_rv32(0);
    let list = near_misses(ir);
    assert!(list.len() >= 5, "expected at least 5 near-misses");
    for nm in list {
        let sym = symbol_of(&nm.ir, nm.path);
        let err = llvm_ir::read(&nm.ir, &sym).expect_err(&format!(
            "near-miss `{}` must be refused by checker",
            nm.what
        ));
        assert!(
            err.contains(nm.checker),
            "near-miss `{}`: expected `{}` in:\n{err}",
            nm.what,
            nm.checker
        );
    }
}

/// Tier 2: builds all 7 certificates on both `debuginfo=0` and `debuginfo=2`
/// RV32IM IR and asserts deterministic query text.
#[test]
#[ignore = "tier2"]
fn tier2_xcorr_fft_len_builds_all_certificates() {
    let _budget = recant_meter_budgets::budget!();
    for dbg in [0u8, 2u8] {
        let ir = ir_rv32(dbg);
        let c1 = xcorr_certs(ir);
        let c2 = xcorr_certs(ir);
        assert_eq!(c1.len(), 7, "dbg={dbg}");
        for (a, b) in c1.iter().zip(&c2) {
            assert_eq!(a.name, b.name, "dbg={dbg}");
            assert_eq!(
                a.query, b.query,
                "non-deterministic query for {} (dbg={dbg})",
                a.name
            );
        }
    }
}

/// Z3 proof: proves all 7 certificates (`lift`, `lift-struct`, `lift-sim`,
/// `backend`, `backend-sim`, `backend-back`, `backend-back-sim`) on both
/// `debuginfo=0` and `debuginfo=2` RV32IM IR.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn xcorr_fft_len_proves_all_certificates_in_z3() {
    let s = z3();
    for dbg in [0u8, 2u8] {
        let ir = ir_rv32(dbg);
        for c in xcorr_certs(ir) {
            let v = prove(&s, &c)
                .unwrap_or_else(|e| panic!("xcorr::fft_len dbg={dbg} {}: {e}", c.name));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "xcorr::fft_len dbg={dbg} {}: {:?}",
                c.name,
                v.outcome
            );
        }
    }
}
