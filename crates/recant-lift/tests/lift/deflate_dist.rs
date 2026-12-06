//! Real-IR lift, exhaustive execution, and near-miss tests for untouched
//! production `recant_workloads::deflate::dist_index` on RV32IM (#1324):
//!
//! - multi-line `switch i16` terminator with panic arm and default fallthrough,
//! - lowered into `icmp eq` + `br i1` while preserving constant-phi table bounds
//!   over the 30-entry `DIST_BASE` table,
//! - exhaustive bit-exact forward and backward parity across all 65,535 valid
//!   `u16` distances (`1..=65535`) on R-MIR and on compiled PISA-T across all
//!   30 table boundaries, switch cases, and dense RFC 1951 coverage.

use crate::{deflate_dist_ir, ir, key_gen_ir, target32_ir};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::inflate::DIST_BASE;

fn ir_whole() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn ir_deflate_crate() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
        let src = std::path::Path::new(root)
            .canonicalize()
            .expect("workloads src");
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("lift-deflate-dist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let lib = dir.join("lib.rs");
        std::fs::write(
            &lib,
            target32_ir::deflate_crate(src.to_str().expect("utf8")),
        )
        .expect("write lib.rs");
        let out = ir::compile_crate_for(
            lib.to_str().expect("utf8"),
            "workloads",
            0,
            recant_lift::llvm::RUSTC_TARGET,
        );
        std::fs::remove_dir_all(&dir).ok();
        out
    })
}

fn reference(dist: u16) -> (u32, u32) {
    let i = DIST_BASE
        .iter()
        .rposition(|&b| b <= dist)
        .expect("dist >= 1");
    (i as u32, u32::from(dist - DIST_BASE[i]))
}

fn sample_distances() -> Vec<u16> {
    let mut ds = vec![1u16, 2, 3, 4, 5, 6, 7, 8, 9, 32767, 32768, 32769, 65535];
    for &b in &DIST_BASE {
        if b > 1 {
            ds.push(b - 1);
        }
        ds.push(b);
        if b < u16::MAX {
            ds.push(b + 1);
        }
    }
    ds.sort_unstable();
    ds.dedup();
    ds
}

fn verify_dist(
    ir: &str,
    sym: &str,
    tag: &str,
    interp_dists: impl IntoIterator<Item = u16>,
    emu_dists: &[u16],
) {
    let l: Lifted =
        recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("deflate::dist_index ({tag}): {e}"));
    assert_eq!(l.inputs, [16], "{tag}");
    assert_eq!(l.out_widths, [32, 32], "{tag}");
    let w = l
        .memory
        .as_ref()
        .expect("DIST_BASE constant table in memory");
    let tbl = &w.memory.arrays[0];
    assert_eq!(
        (tbl.bytes, tbl.len(), tbl.slot_len(), w.msize()),
        (60, 30, Some(32), 32),
        "{tag}: DIST_BASE exact len 30 padded to 32 slots"
    );
    assert_eq!(tbl.init.as_ref().map(Vec::len), Some(30), "{tag}");

    let mut mem = vec![0u32; w.msize() as usize];
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    let c = recant_mir::wf::check(&w.module).expect("checked");
    for inst in w.module.main.blocks.iter().flat_map(|blk| &blk.body) {
        if let recant_mir::ir::Instr::Mem { addr, .. } = inst {
            assert!(
                recant_backend::flow::mem::proven(addr, w.msize()),
                "{tag}: address {addr:?} must be proven below msize {}",
                w.msize()
            );
        }
    }
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    assert!(
        b.stubs().is_empty(),
        "{tag}: padded DIST_BASE must emit no bounds-guard stubs"
    );
    let guarded = b
        .steps
        .iter()
        .flat_map(|s| &s.insts)
        .filter(|i| i.rule.ends_with("-guarded"))
        .count();
    assert_eq!(guarded, 0, "{tag}: no guarded memory rules");

    for d in interp_dists {
        let (want_code, want_extra) = reference(d);
        let mut start = w.store(&l, &[u32::from(d)]);
        start.extend_from_slice(&mem);
        let mut end = start.clone();
        end[l.outputs[0]] = want_code;
        end[l.outputs[1]] = want_extra;

        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "forward interp {tag} dist={d}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "backward interp {tag} dist={d}"
        );
        if emu_dists.contains(&d) {
            for (from, to, dir) in [
                (&start, &end, EmuDir::Forward),
                (&end, &start, EmuDir::Backward),
            ] {
                match b.run(b.load(from, dir), 10_000_000) {
                    Outcome::Done(m) => assert_eq!(&m, to, "emu {dir:?} {tag} dist={d}"),
                    o => panic!("emu {dir:?} {tag} dist={d}: {o:?}"),
                }
            }
        }
    }
}

#[test]
fn deflate_dist_index_lifts_and_matches_native_on_both_builds() {
    let samples = sample_distances();
    for (tag, ir) in [
        ("whole-crate dbg=0", ir_whole()),
        ("deflate-crate dbg=0", ir_deflate_crate()),
    ] {
        verify_dist(
            ir,
            &deflate_dist_ir::symbol(ir),
            tag,
            samples.iter().copied(),
            &samples,
        );
    }
}

#[test]
fn deflate_dist_index_exhaustive_all_65535_inputs_on_rmir_and_boundaries_on_pisa() {
    let ir = ir_whole();
    let sym = deflate_dist_ir::symbol(ir);
    let mut pisa: Vec<u16> = sample_distances();
    for d in (1u16..=32768).step_by(31) {
        pisa.push(d);
    }
    pisa.sort_unstable();
    pisa.dedup();
    verify_dist(ir, &sym, "exhaustive dbg=0", 1u16..=u16::MAX, &pisa);
}

#[test]
fn deflate_dist_index_refuses_real_ir_near_misses_by_name() {
    let ir = ir_whole();
    let nms = deflate_dist_ir::near_misses(ir);
    assert_eq!(nms.len(), 11);
    for nm in nms {
        let sym = deflate_dist_ir::symbol(&nm.ir);
        let err = recant_lift::lift(&nm.ir, &sym)
            .expect_err(&format!("near miss `{}` unexpectedly lifted", nm.what))
            .to_string();
        assert!(
            err.contains(nm.lifter),
            "near miss `{}`: expected {:?} in refusal {:?}",
            nm.what,
            nm.lifter,
            err
        );
    }

    // Functions without a `switch` must not be rejected for using `%sw.*` names.
    let no_sw = concat!(
        "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\n",
        "define dso_local i32 @no_switch_sw_name(i32 noundef %0) {\n",
        "start:\n",
        "  %sw.0.0 = add i32 %0, 1\n",
        "  ret i32 %sw.0.0\n",
        "}\n",
    );
    let l = recant_lift::lift(no_sw, "no_switch_sw_name").expect("non-switch %sw.0.0 lifts");
    let c = l.checked().expect("checked");
    let got = run(&c, Dir::Forward, FUEL, 64, &l.store(&[41])).expect("runs");
    assert_eq!(got[l.outputs[0]], 42);
}
