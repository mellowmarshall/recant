//! Real-IR lift, exhaustive execution, and near-miss tests for untouched
//! production `recant_workloads::fft::twiddle_q15` on RV32IM (#1308):
//!
//! - `{ i16, i16 }` tuple return (`define`, `insertvalue`, `ret`),
//! - chained negative constant byte-offset table GEP (`getelementptr i8, -2048`),
//! - `phi ptr` merging two indexed pointers into the same constant global table,
//! - branch-refined acyclic CFG constant-table index bounds (`0 <= k < 2048`
//!   split at `k < 1025`), verified on `debuginfo=0`, `debuginfo=2`, and
//!   whole-crate `recant-workloads` IR.

use crate::{fft_twiddle_ir, key_gen_ir};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::fft;

fn ir_standalone(dbg: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match dbg {
        0 => &IR0,
        _ => &IR2,
    };
    slot.get_or_init(|| {
        fft_twiddle_ir::standalone(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), dbg)
    })
}

fn ir_whole() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

const SAMPLE_INDICES: &[usize] = &[0, 1, 2, 128, 512, 1023, 1024, 1025, 1026, 1536, 2046, 2047];

fn verify_twiddle(
    ir: &str,
    sym: &str,
    tag: &str,
    interp_indices: impl IntoIterator<Item = usize>,
    emu_indices: &[usize],
) {
    let l: Lifted =
        recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("fft::twiddle_q15 ({tag}): {e}"));
    assert_eq!(l.inputs, [32], "{tag}");
    assert_eq!(l.out_widths, [16, 16], "{tag}");
    let w = l.memory.as_ref().expect("constant table in data memory");
    let tbl = &w.memory.arrays[0];
    assert_eq!(
        (tbl.bytes, tbl.len(), tbl.slot_len(), w.msize()),
        (2050, 1025, Some(2048), 2048),
        "{tag}: QUARTER_COS_Q15 exact len 1025 padded to 2048 slots"
    );
    assert_eq!(tbl.init.as_ref().map(Vec::len), Some(1025), "{tag}");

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
        "{tag}: padded QUARTER_COS_Q15 must emit no bounds-guard stubs"
    );
    let guarded = b
        .steps
        .iter()
        .flat_map(|s| &s.insts)
        .filter(|i| i.rule.ends_with("-guarded"))
        .count();
    assert_eq!(guarded, 0, "{tag}: no guarded memory rules");

    for k in interp_indices {
        let (want_cos, want_sin) = fft::twiddle_q15(k);
        let mut start = w.store(&l, &[k as u32]);
        start.extend_from_slice(&mem);
        let mut end = start.clone();
        end[l.outputs[0]] = u32::from(want_cos as u16);
        end[l.outputs[1]] = u32::from(want_sin as u16);

        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "forward interp {tag} k={k}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "backward interp {tag} k={k}"
        );
        if emu_indices.contains(&k) {
            for (from, to, dir) in [
                (&start, &end, EmuDir::Forward),
                (&end, &start, EmuDir::Backward),
            ] {
                match b.run(b.load(from, dir), 10_000_000) {
                    Outcome::Done(m) => assert_eq!(&m, to, "emu {dir:?} {tag} k={k}"),
                    o => panic!("emu {dir:?} {tag} k={k}: {o:?}"),
                }
            }
        }
    }
}

#[test]
fn fft_twiddle_q15_lifts_and_matches_native_on_all_variants() {
    let s0 = ir_standalone(0);
    let s2 = ir_standalone(2);
    let wk = ir_whole();
    verify_twiddle(
        s0,
        &fft_twiddle_ir::symbol(s0),
        "standalone dbg=0",
        SAMPLE_INDICES.iter().copied(),
        SAMPLE_INDICES,
    );
    verify_twiddle(
        s2,
        &fft_twiddle_ir::symbol(s2),
        "standalone dbg=2",
        SAMPLE_INDICES.iter().copied(),
        SAMPLE_INDICES,
    );
    verify_twiddle(
        wk,
        &fft_twiddle_ir::symbol(wk),
        "whole-crate dbg=0",
        SAMPLE_INDICES.iter().copied(),
        SAMPLE_INDICES,
    );
}

#[test]
fn fft_twiddle_q15_exhaustive_all_2048_inputs_on_rmir_and_pisa() {
    let s0 = ir_standalone(0);
    let all: Vec<usize> = (0..fft::MAX_LEN / 2).collect();
    verify_twiddle(
        s0,
        &fft_twiddle_ir::symbol(s0),
        "exhaustive dbg=0",
        all.iter().copied(),
        &all,
    );
}

#[test]
fn fft_twiddle_q15_refuses_real_ir_near_misses_by_name() {
    let s0 = ir_standalone(0);
    let misses = fft_twiddle_ir::near_misses(s0);
    assert_eq!(misses.len(), 10);
    for nm in &misses {
        let sym = fft_twiddle_ir::symbol(&nm.ir);
        match recant_lift::lift(&nm.ir, &sym) {
            Ok(_) => panic!("near miss `{}` unexpectedly lifted", nm.what),
            Err(e) => {
                let msg = e.to_string();
                assert!(
                    msg.contains(nm.lifter),
                    "near miss `{}`: expected `{}` in `{msg}`",
                    nm.what,
                    nm.lifter
                );
            }
        }
    }
}

#[test]
fn table_ptr_stays_inactive_on_positive_byte_offset_table_gep() {
    let ir = concat!(
        "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\n",
        "@T = private unnamed_addr constant [8 x i8] c\"\\01\\02\\03\\04\\05\\06\\07\\08\", align 2\n",
        "define dso_local i8 @hi_byte(i32 noundef %0) {\n",
        "start:\n",
        "  %m = and i32 %0, 3\n",
        "  %p = getelementptr inbounds nuw [2 x i8], ptr @T, i32 %m\n",
        "  %q = getelementptr inbounds nuw i8, ptr %p, i32 1\n",
        "  %v = load i8, ptr %q, align 1\n",
        "  ret i8 %v\n",
        "}\n",
    );
    let err = recant_lift::lift(ir, "hi_byte")
        .expect_err("stride-2 table read as i8 should reach base memory reader")
        .to_string();
    assert!(
        !err.contains("misaligned constant byte offset"),
        "table_ptr must stay inactive on positive byte-offset GEP: {err}"
    );
}
