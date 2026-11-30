//! Real-IR certificates and near-misses for top-level
//! `recant_workloads::pid::PidQ15::step` on RV32IM (#637):
//!
//! - Mixed-width constant-offset `&mut PidQ15` struct fields (`i64`, `i32`, `i16`).
//! - Two-word `i64` memory (`load i64` / `store i64`), `zext i16 to i64`,
//!   `shl i64` by constant 1..=31, and non-constant `select i1, i64, i64`.
//! - `trunc nuw`, constant-value `store`, and `!range` metadata on `load`.
//! - End-to-end certificate suite (`lift-mem`, `lift-struct`, `backend-sim`,
//!   `backend-back`, `backend-back-sim`) proved with Z3 on `debuginfo=0` and
//!   `debuginfo=2`, plus 8 single-line real-IR near-misses refused by name and
//!   3 mutated two-word group lemmas (`zext`, `shl`, `select`) refuted by Z3.

#[path = "../../../recant-lift/tests/support/pid_step_ir.rs"]
mod pid_step_ir;

use crate::support::{prove, z3};
use pid_step_ir::{compile_workloads, near_misses, step_symbol};
use recant_backend::compile_mem;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_mem;
use recant_smt::lift_struct;
use recant_smt::lift_two64;
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_two64;
use recant_smt::sim_backend;
use recant_smt::sim_lift;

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

fn both(ir: &str) -> (String, Func, Lifted) {
    let sym = step_symbol(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker PidQ15::step: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter PidQ15::step: {e}"));
    (sym, f, l)
}

/// Build the full certificate suite for `pid::PidQ15::step`:
/// - `end_to_end`: the 5 composable end-to-end proof certificates (`lift-mem`,
///   `lift-struct`, `backend-sim`, `backend-back`, `backend-back-sim`) that
///   discharge LLVM -> wrapped R-MIR -> PISA-T forward & backward under Z3.
/// - `monolithic`: `lift`, `lift-sim`, and `backend` (built deterministically;
///   as single QF_BV queries over three 64-bit multiplies / 2868 PISA-T steps
///   they exceed Z3 rlimit, which is why `lift-struct` and `backend-sim` exist).
fn step_certs(ir: &str) -> (Vec<Certificate>, Vec<Certificate>) {
    let (_sym, f, l) = both(ir);
    let name = "pid::PidQ15::step";
    let c_lift = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("PidQ15 struct in data memory");
    let c_mem = wf::check(&w.module).expect("wrapped checked");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let end_to_end = vec![
        lift_mem::wrapper(&f, &l, name).expect("lift-mem"),
        lift_struct::certificate(&f, &l, name).expect("lift-struct"),
        sim_backend::backend(&c_mem, &p, name).expect("backend-sim"),
        backend_cert::backend_back(&p, name).expect("backend-back"),
        sim_backend::backend_back(&c_mem, &p, &format!("{name} back")).expect("backend-back-sim"),
    ];
    let monolithic = vec![
        cert_lift::lift(&f, &c_lift, &Io::of(&l), name).expect("lift"),
        sim_lift::lift(&f, &l, name).expect("lift-sim"),
        backend_cert::backend(&c_mem, &p, name).expect("backend"),
    ];
    (end_to_end, monolithic)
}

/// Fast Tier 1 check: `pid::PidQ15::step` reads cleanly in both readers on
/// `debuginfo=0` and `debuginfo=2` RV32IM IR, builds `lift-mem` and the new
/// two-word rule lemmas (`zext`, `shl`, `select`), and refuses all 8
/// single-line real-IR near-misses by name.
#[test]
fn pid_step_reads_and_refuses_near_misses() {
    for dbg in [0u8, 2] {
        let (_sym, f, l) = both(ir_rv32(dbg));
        lift_mem::wrapper(&f, &l, "pid::PidQ15::step").expect("lift-mem");
        let lemmas = lift_two64::lemmas(&f).expect("two64 lemmas");
        for rule in [
            "lift-rule two-word zext",
            "lift-rule two-word shl",
            "lift-rule two-word select",
            "lift-rule two-word mul",
            "lift-rule two-word sext",
            "lift-rule two-word icmp.slt",
        ] {
            assert!(
                lemmas.iter().any(|c| c.name == rule),
                "dbg={dbg}: missing {rule} in two64 lemmas"
            );
        }
    }

    let ir = ir_rv32(0);
    let sym = step_symbol(ir);
    let nms = near_misses(ir);
    assert_eq!(nms.len(), 8);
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

/// Tier 2 budgeted check: all 8 certificates for `pid::PidQ15::step`
/// (`lift-mem`, `lift-struct`, `backend-sim`, `backend-back`, `backend-back-sim`,
/// `lift`, `lift-sim`, `backend`) build deterministically on both `debuginfo=0`
/// and `debuginfo=2` RV32IM IR.
#[test]
#[ignore = "tier2"]
fn tier2_pid_step_builds_all_certificates_deterministically() {
    let _budget = recant_meter_budgets::budget!();
    for dbg in [0u8, 2] {
        let ir = ir_rv32(dbg);
        let (ea, ma) = step_certs(ir);
        let (eb, mb) = step_certs(ir);
        assert_eq!(ea.len(), 5);
        assert_eq!(ma.len(), 3);
        for (x, y) in ea.iter().chain(&ma).zip(eb.iter().chain(&mb)) {
            assert_eq!(x.query, y.query, "dbg={dbg} {:?} {}", x.claim, x.name);
        }
        let lift_struct = &ea[1];
        for rule in [
            "lift-rule two-word zext",
            "lift-rule two-word shl",
            "lift-rule two-word select",
            "lift-rule two-word mul",
            "lift-rule two-word sext",
            "lift-rule two-word icmp.slt",
        ] {
            assert!(
                lift_struct.lemmas.iter().any(|c| c.name == rule),
                "dbg={dbg}: missing {rule} in lift-struct"
            );
        }
    }
}

/// All 5 end-to-end certificates (`lift-mem`, `lift-struct` with all 45 rule
/// lemmas, `backend-sim`, `backend-back`, `backend-back-sim`) for
/// `pid::PidQ15::step` prove with Z3 on both `debuginfo=0` and `debuginfo=2`
/// RV32IM IR, and corrupting any of the 3 new two-word group decompositions
/// (`zext`, `shl`, `select`) is refuted by Z3.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pid_step_certificates_prove_with_z3() {
    let s = z3();
    for dbg in [0u8, 2] {
        let (end_to_end, _monolithic) = step_certs(ir_rv32(dbg));
        for cert in end_to_end {
            let v = prove(&s, &cert).unwrap_or_else(|e| {
                panic!("PidQ15::step dbg={dbg} {:?} {}: {e}", cert.claim, cert.name)
            });
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "PidQ15::step dbg={dbg} {:?} {}: {:?}",
                cert.claim,
                cert.name,
                v.outcome
            );
        }
    }

    // Corrupt each of the 3 new two-word groups and verify Z3 refutes the lemma.
    let (_sym, f, _l) = both(ir_rv32(0));

    // 1. `zext i16 to i64`: corrupt high word from `freeze 0` to `freeze 1`.
    let mut bad_zext = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Cast { op, .. } if op == "zext"))
        .expect("zext group")
        .clone();
    bad_zext.words[1].kind = Kind::Freeze(Arg::Int(1));
    let out = prove(&s, &lift_two64::lemma(&bad_zext).expect("bad zext lemma"))
        .expect("solver runs on bad zext")
        .outcome;
    assert!(
        matches!(out, Outcome::Refuted(_)),
        "corrupted zext group must be refuted, got {out:?}"
    );

    // 2. `shl i64`: corrupt high-word carry shift `32 - k` by 1.
    let mut bad_shl = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Bin { op, .. } if op == "shl"))
        .expect("shl group")
        .clone();
    for w in &mut bad_shl.words {
        if let Kind::Bin {
            op, b: Arg::Int(k), ..
        } = &mut w.kind
            && op == "lshr"
        {
            *k -= 1;
        }
    }
    let out = prove(&s, &lift_two64::lemma(&bad_shl).expect("bad shl lemma"))
        .expect("solver runs on bad shl")
        .outcome;
    assert!(
        matches!(out, Outcome::Refuted(_)),
        "corrupted shl group must be refuted, got {out:?}"
    );

    // 3. `select i1, i64, i64`: swap the two arms on the high word.
    let mut bad_sel = f
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, Kind::Select(..)))
        .expect("select group")
        .clone();
    if let Kind::Select(_, a, b) = &mut bad_sel.words[1].kind {
        std::mem::swap(a, b);
    }
    let out = prove(&s, &lift_two64::lemma(&bad_sel).expect("bad select lemma"))
        .expect("solver runs on bad select")
        .outcome;
    assert!(
        matches!(out, Outcome::Refuted(_)),
        "corrupted select group must be refuted, got {out:?}"
    );
}

/// The checker's half of the lifter's `pid_step` test of #991: the lifetime
/// markers its panic-setup pass drops from `PidQ15::step`'s panic block
/// leave their `declare` and attribute group checked; it refuses each line
/// `llvm-as` rejects, by name.
#[test]
fn pid_step_dropped_lifetime_declarations_are_checked() {
    let ir = ir_rv32(0);
    let sym = step_symbol(ir);
    llvm_ir::read(ir, &sym).expect("PidQ15::step as rustc wrote it");
    let nms = pid_step_ir::lifetime_near_misses(ir);
    assert_eq!(nms.len(), 3);
    for (what, text, want) in nms {
        let err = llvm_ir::read(&text, &sym).expect_err(what);
        assert!(err.contains(want), "{what}: {err}");
    }
}
