//! Trusted-checker reading, full certificate suite, and real-IR near-misses
//! for `pid::round_sat` and `fft::quarter_cos_q15` on RV32IM (#631):
//!
//! - Part A: checker-side panic-path `alloca` and panic-block setup
//!   elimination (`llvm_panic_alloca`) on `debuginfo=0` and `debuginfo=2` IR.
//! - Part B: `range(iK ...)` on `smin`/`smax`, `sext i16 to i64`, and
//!   `icmp slt i64` (`pid::round_sat`).
//! - Part C: guarded-panic `icmp ult` constant-table index bound
//!   (`lift_load::cfg_bound` on `fft::quarter_cos_q15`).
//! - Certificates: `lift`, `lift-struct`, `lift-sim` (plus `lift-mem` for
//!   `fft::quarter_cos_q15`), `backend`, `backend-sim`, `backend-back`, and
//!   `backend-back-sim`.
//! - Near-misses: 5 single-line real-IR edits refused by name by the checker,
//!   and 2 table-bound edits refuted by Z3 on both `cfg load bound` and `lift`.

use crate::support::pid_fft_ir::{FFT_PATH, PID_PATH, compile_workloads, near_misses};
use crate::support::{demangled, prove, z3};
use recant_backend::{compile, compile_mem};
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::llvm_two64;
use recant_smt::{lift_load, lift_mem, lift_struct, sim_backend, sim_lift};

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

/// Build the full certificate suite for `pid::round_sat` (scalar two-word i64).
fn pid_certs(ir: &str) -> Vec<Certificate> {
    let (f, l) = both(ir, PID_PATH);
    let c = l.checked().expect("checked");
    let p = compile(&c).expect("compiles");
    vec![
        cert_lift::lift(&f, &c, &Io::of(&l), PID_PATH).expect("lift"),
        lift_struct::certificate(&f, &l, PID_PATH).expect("lift-struct"),
        sim_lift::lift(&f, &l, PID_PATH).expect("lift-sim"),
        backend_cert::backend(&c, &p, PID_PATH).expect("backend"),
        sim_backend::backend(&c, &p, PID_PATH).expect("backend-sim"),
        backend_cert::backend_back(&p, PID_PATH).expect("backend-back"),
        sim_backend::backend_back(&c, &p, &format!("{PID_PATH} back")).expect("backend-back-sim"),
    ]
}

/// Build the full certificate suite for `fft::quarter_cos_q15` (constant table).
fn fft_certs(ir: &str) -> Vec<Certificate> {
    let (f, l) = both(ir, FFT_PATH);
    let c_lift = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("constant table in data memory");
    let c_mem = wf::check(&w.module).expect("wrapped checked");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    vec![
        cert_lift::lift(&f, &c_lift, &Io::of(&l), FFT_PATH).expect("lift"),
        lift_mem::wrapper(&f, &l, FFT_PATH).expect("lift-mem"),
        lift_struct::certificate(&f, &l, FFT_PATH).expect("lift-struct"),
        sim_lift::lift(&f, &l, FFT_PATH).expect("lift-sim"),
        backend_cert::backend(&c_mem, &p, FFT_PATH).expect("backend"),
        sim_backend::backend(&c_mem, &p, FFT_PATH).expect("backend-sim"),
        backend_cert::backend_back(&p, FFT_PATH).expect("backend-back"),
        sim_backend::backend_back(&c_mem, &p, &format!("{FFT_PATH} back"))
            .expect("backend-back-sim"),
    ]
}

/// Tier 1 representative: both kernels read cleanly in the checker on
/// `debuginfo=0` RV32IM IR and emit the expected rule lemmas (`two-word sext`,
/// `two-word icmp.slt`, `cfg load bound`). The full determinism suite across
/// `debuginfo=0` and `debuginfo=2` runs under a budget in
/// [`tier2_pid_round_sat_and_fft_quarter_cos_build_all_certificates`].
#[test]
fn pid_round_sat_and_fft_quarter_cos_build_lift_lemmas() {
    let ir = ir_rv32(0);

    let (pf, pl) = both(ir, PID_PATH);
    let pc = pl.checked().expect("checked");
    let pid_lift = cert_lift::lift(&pf, &pc, &Io::of(&pl), PID_PATH).expect("lift");
    assert!(
        pid_lift
            .lemmas
            .iter()
            .any(|c| c.name == "lift-rule two-word sext"),
        "pid dbg=0: missing two-word sext lemma"
    );
    assert!(
        pid_lift
            .lemmas
            .iter()
            .any(|c| c.name == "lift-rule two-word icmp.slt"),
        "pid dbg=0: missing two-word icmp.slt lemma"
    );

    let (ff, fl) = both(ir, FFT_PATH);
    let fft_struct = lift_struct::certificate(&ff, &fl, FFT_PATH).expect("lift-struct");
    assert!(
        fft_struct
            .lemmas
            .iter()
            .any(|c| c.name == "lift-rule cfg load bound"),
        "fft dbg=0: missing cfg load bound lemma"
    );
}

/// Tier 2 full certificate determinism check: both kernels read cleanly in the
/// checker on `debuginfo=0` and `debuginfo=2` RV32IM IR, build all certificates
/// deterministically, and carry the expected rule lemmas (`two-word sext`,
/// `two-word icmp.slt`, `cfg load bound`).
#[test]
#[ignore = "tier2"]
fn tier2_pid_round_sat_and_fft_quarter_cos_build_all_certificates() {
    let _budget = recant_meter_budgets::budget!();
    for dbg in [0u8, 2] {
        let ir = ir_rv32(dbg);

        let a = pid_certs(ir);
        let b = pid_certs(ir);
        assert_eq!(a.len(), 7);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.query, y.query, "pid dbg={dbg} {}", x.name);
        }
        let pid_lift = &a[0];
        assert!(
            pid_lift
                .lemmas
                .iter()
                .any(|c| c.name == "lift-rule two-word sext"),
            "pid dbg={dbg}: missing two-word sext lemma"
        );
        assert!(
            pid_lift
                .lemmas
                .iter()
                .any(|c| c.name == "lift-rule two-word icmp.slt"),
            "pid dbg={dbg}: missing two-word icmp.slt lemma"
        );

        let fa = fft_certs(ir);
        let fb = fft_certs(ir);
        assert_eq!(fa.len(), 8);
        for (x, y) in fa.iter().zip(&fb) {
            assert_eq!(x.query, y.query, "fft dbg={dbg} {}", x.name);
        }
        let fft_struct = &fa[2];
        assert!(
            fft_struct
                .lemmas
                .iter()
                .any(|c| c.name == "lift-rule cfg load bound"),
            "fft dbg={dbg}: missing cfg load bound lemma"
        );
    }
}

/// Real-IR near-misses: the 5 reader-refused edits are refused by name by the
/// checker, while the 2 CFG table-bound edits read cleanly in the checker and
/// produce `lift-rule cfg load bound` lemmas (refuted by Z3 below).
#[test]
fn real_ir_near_misses_are_refused_or_build_cfg_bound_lemmas() {
    let ir = ir_rv32(0);
    let nms = near_misses(ir);
    assert_eq!(nms.len(), 7);
    let mut refused = 0usize;
    let mut cfg_checked = 0usize;
    for nm in nms {
        let sym = symbol_of(&nm.ir, nm.path);
        match nm.checker {
            Some(want) => {
                let err = llvm_two64::read(&nm.ir, &sym)
                    .expect_err(&format!("expected checker two64 refusal for `{}`", nm.what));
                assert!(
                    err.contains(want),
                    "{}: expected {:?} in checker refusal {:?}",
                    nm.what,
                    want,
                    err
                );
                llvm_ir::read(&nm.ir, &sym)
                    .expect_err(&format!("expected llvm_ir::read refusal for `{}`", nm.what));
                refused += 1;
            }
            None => {
                let f = llvm_ir::read(&nm.ir, &sym)
                    .unwrap_or_else(|e| panic!("{}: checker should read IR: {e}", nm.what));
                let load = f
                    .blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .find(|i| matches!(i.kind, llvm_ir::Kind::Load { .. }))
                    .expect("table load");
                let lemmas = lift_load::lemmas(&f, load).expect("load lemmas");
                assert!(
                    lemmas.iter().any(|c| c.name == "lift-rule cfg load bound"),
                    "{}: expected cfg load bound lemma",
                    nm.what
                );
                cfg_checked += 1;
            }
        }
    }
    assert_eq!((refused, cfg_checked), (5, 2));
}

/// All 7 certificates of `pid::round_sat` prove with Z3 on both `debuginfo=0`
/// and `debuginfo=2` RV32IM IR.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pid_round_sat_all_certificates_prove_with_z3() {
    let s = z3();
    for dbg in [0u8, 2] {
        for cert in pid_certs(ir_rv32(dbg)) {
            let v = prove(&s, &cert)
                .unwrap_or_else(|e| panic!("pid::round_sat dbg={dbg} {}: {e}", cert.name));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "pid::round_sat dbg={dbg} {}: {:?}",
                cert.name,
                v.outcome
            );
        }
    }
}

/// All 8 certificates of `fft::quarter_cos_q15` prove with Z3 on both
/// `debuginfo=0` and `debuginfo=2` RV32IM IR, and both CFG table-bound
/// near-misses are refuted by Z3 on both `lift-rule cfg load bound` and `lift`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn fft_quarter_cos_q15_all_certificates_prove_and_near_misses_refute_with_z3() {
    let s = z3();
    for dbg in [0u8, 2] {
        for cert in fft_certs(ir_rv32(dbg)) {
            let v = prove(&s, &cert)
                .unwrap_or_else(|e| panic!("fft::quarter_cos_q15 dbg={dbg} {}: {e}", cert.name));
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "fft::quarter_cos_q15 dbg={dbg} {}: {:?}",
                cert.name,
                v.outcome
            );
        }
    }

    // Refute both CFG table-bound near-misses (off-by-one 1026 and inverted branch).
    let good_ir = ir_rv32(0);
    let (_, good_lift) = both(good_ir, FFT_PATH);
    let good_checked = good_lift.checked().expect("checked");
    let mut refuted = 0usize;
    for nm in near_misses(good_ir) {
        if nm.checker.is_some() {
            continue;
        }
        let sym = symbol_of(&nm.ir, nm.path);
        let bad_f = llvm_ir::read(&nm.ir, &sym).expect("checker reads near-miss");
        let load = bad_f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|i| matches!(i.kind, llvm_ir::Kind::Load { .. }))
            .expect("table load");
        let bnd = lift_load::lemmas(&bad_f, load)
            .expect("load lemmas")
            .into_iter()
            .find(|c| c.name == "lift-rule cfg load bound")
            .expect("cfg load bound");
        let out_bnd = prove(&s, &bnd)
            .expect("solver runs on cfg load bound")
            .outcome;
        assert!(
            matches!(out_bnd, Outcome::Refuted(_)),
            "{}: expected Refuted on cfg load bound, got {out_bnd:?}",
            nm.what
        );
        let lift_cert = cert_lift::lift(&bad_f, &good_checked, &Io::of(&good_lift), nm.what)
            .expect("lift cert builds");
        let out_lift = prove(&s, &lift_cert).expect("solver runs on lift").outcome;
        assert!(
            matches!(out_lift, Outcome::Refuted(_)),
            "{}: expected Refuted on lift, got {out_lift:?}",
            nm.what
        );
        refuted += 1;
    }
    assert_eq!(refuted, 2);
}
