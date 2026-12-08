//! Real-IR lift, execution, native parity, out-of-bounds panic parity,
//! near-miss refusal, and semantic mutant tests for untouched production
//! `recant_workloads::qconv::QTensor::at` and `recant_workloads::qconv::Filter::at`
//! on RV32IM (`debuginfo=0` and `debuginfo=2`, #1458).

use crate::{key_gen_ir, qconv_at_ir};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::qconv::{Filter, QTensor};
use std::panic::catch_unwind;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    qconv_at_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// Build data memory for `QTensor::at` or `Filter::at`: struct region words at
/// `arrays[0]` (populated strictly at structurally discovered byte offsets)
/// followed by the disjoint virtual byte-slice words at `arrays[1]` (each byte
/// zero-extended to `u32`, unused capacity/padding zeroed).
fn build_mem(l: &Lifted, info: &qconv_at_ir::AtInfo, shape: [u32; 4], data: &[i8]) -> Vec<u32> {
    let w = l.memory.as_ref().expect("wrapped memory");
    let struct_arr = &w.memory.arrays[0];
    let slice_arr = &w.memory.arrays[1];
    assert_eq!(struct_arr.base, 0);
    assert!(!struct_arr.slice);
    assert!(slice_arr.slice);
    assert_eq!(slice_arr.width, 8);
    assert!(
        slice_arr.base >= struct_arr.len(),
        "virtual byte slice must be disjoint from struct region"
    );
    assert!(
        data.len() as u32 <= slice_arr.bytes,
        "data len {} exceeds placed capacity {}",
        data.len(),
        slice_arr.bytes
    );

    let mut mem = vec![0u32; w.msize() as usize];
    // Struct words at structurally discovered byte offsets (word = off / 4).
    mem[(info.len_off / 4) as usize] = data.len() as u32;
    mem[(info.shape_offs[0] / 4) as usize] = shape[1];
    mem[(info.shape_offs[1] / 4) as usize] = shape[2];
    mem[(info.shape_offs[2] / 4) as usize] = shape[3];
    // Disjoint virtual byte-slice elements zero-extended to 32 bits.
    let base = slice_arr.base as usize;
    for (i, &b) in data.iter().enumerate() {
        mem[base + i] = u32::from(b as u8);
    }
    mem
}

/// Execute lifted `QTensor::at` or `Filter::at` on R-MIR (forward & backward)
/// and compiled PISA-T (forward & backward), verifying read-only memory
/// preservation and returning the lifted `i8` output.
fn exec_at(
    l: &Lifted,
    info: &qconv_at_ir::AtInfo,
    shape: [u32; 4],
    data: &[i8],
    coords: [u32; 4],
    label: &str,
) -> i8 {
    let w = l.memory.as_ref().expect("wrapped memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let mem = build_mem(l, info, shape, data);
    let mut start = w.store(l, &coords);
    start.extend_from_slice(&mem);

    let got = run(&c, Dir::Forward, FUEL, 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd interp"
    );
    assert_eq!(
        &got[got.len() - mem.len()..],
        &mem[..],
        "{label}: read-only struct and slice memory must stay unchanged"
    );
    for (from, to, dir) in [
        (&start, &got, EmuDir::Forward),
        (&got, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{label} emu {dir:?}"),
            o => panic!("{label} emu {dir:?}: {o:?}"),
        }
    }
    let raw = got[l.outputs[0]];
    assert!(raw < 256, "{label}: i8 output word {raw} must be < 256");
    raw as u8 as i8
}

#[test]
fn qtensor_and_filter_at_lift_and_match_native_across_dbg0_and_dbg2() {
    let sample: Vec<i8> = vec![-128, -1, 0, 1, 127, -42, 42, -127, 126, -2, 3, -4];
    let shape_u = [2usize, 2, 1, 3];
    let shape32 = [2u32, 2, 1, 3];
    let tensor = QTensor::new(shape_u, sample.clone(), -5);
    let filter = Filter {
        shape: shape_u,
        data: sample.clone(),
    };

    for (dbg_tag, ir) in [("dbg0", whole_dbg0()), ("dbg2", whole_dbg2())] {
        let qsym = qconv_at_ir::qtensor_at(ir);
        let fsym = qconv_at_ir::filter_at(ir);
        for (kind, sym, is_filter) in [
            ("QTensor::at", qsym.as_str(), false),
            ("Filter::at", fsym.as_str(), true),
        ] {
            let info = qconv_at_ir::inspect(ir, sym);
            let spec = info.spec();
            // Test power-of-2 capacity (16), non-power-of-2 capacity (12), and cap 1.
            for (cap, want_slots) in [(16u32, 16u32), (12u32, 16u32), (1u32, 1u32)] {
                let label = format!("{dbg_tag} {kind} cap={cap}");
                let l = recant_lift::lift_with(ir, sym, &[(&spec, cap)])
                    .unwrap_or_else(|e| panic!("{label}: {e}"));
                assert_eq!(l.inputs, [32; 8], "{label} inputs");
                assert_eq!(l.out_widths, [8], "{label} out_widths");
                assert_eq!(l.outputs.len(), 1, "{label} outputs");
                assert_eq!(l.panics.len(), 1, "{label} guarded panic");
                assert!(
                    l.panics[0].callee.contains("panic_bounds_check"),
                    "{label}: {:?}",
                    l.panics[0].callee
                );
                assert_eq!(l.slices.len(), 1, "{label} slices");
                assert_eq!(l.slices[0].ptr, spec, "{label} slice ptr");
                assert_eq!(l.slices[0].len, info.len_ssa, "{label} slice len");
                assert_eq!(l.slices[0].capacity, cap, "{label} slice cap");

                let w = l.memory.as_ref().expect("memory wrapper");
                assert_eq!(w.memory.arrays.len(), 2, "{label} two disjoint regions");
                let struct_words = info.struct_bytes / 4;
                assert_eq!(w.memory.arrays[0].base, 0);
                assert_eq!(w.memory.arrays[0].len(), struct_words);
                assert_eq!(w.memory.arrays[1].base, struct_words);
                assert_eq!(w.memory.arrays[1].slot_len(), Some(want_slots));
                assert_eq!(w.msize(), struct_words + want_slots, "{label} msize");
                assert_eq!(
                    w.memory.words.iter().filter(|x| x.stored).count(),
                    0,
                    "{label} read-only"
                );
                let c = recant_mir::wf::check(&w.module).expect("checked");
                assert_eq!(
                    recant_mir::park::check(&c),
                    Ok(()),
                    "{label}: 0 Burn / park check"
                );

                if cap == 1 {
                    let one = [-128i8];
                    let t1 = QTensor::new([1, 1, 1, 1], one.to_vec(), 0);
                    let f1 = Filter {
                        shape: [1, 1, 1, 1],
                        data: one.to_vec(),
                    };
                    let got = exec_at(&l, &info, [1, 1, 1, 1], &one, [0, 0, 0, 0], &label);
                    let want = if is_filter {
                        f1.at(0, 0, 0, 0)
                    } else {
                        t1.at(0, 0, 0, 0)
                    };
                    assert_eq!(got, want, "{label} single element -128");
                    continue;
                }

                // Exhaustive in-bounds parity across all 12 elements (0, interior, len-1,
                // covering -128, -1, 0, 1, 127).
                for b in 0..shape_u[0] {
                    for y in 0..shape_u[1] {
                        for x in 0..shape_u[2] {
                            for ch in 0..shape_u[3] {
                                let want = if is_filter {
                                    filter.at(b, y, x, ch)
                                } else {
                                    tensor.at(b, y, x, ch)
                                };
                                let got = exec_at(
                                    &l,
                                    &info,
                                    shape32,
                                    &sample,
                                    [b as u32, y as u32, x as u32, ch as u32],
                                    &label,
                                );
                                assert_eq!(got, want, "{label} ({b},{y},{x},{ch})");
                            }
                        }
                    }
                }

                // RV32IM 32-bit wrapping index into bounds:
                // b = 0x8000_0000, h = 2 -> b.wrapping_mul(h) == 0, then y=1, w=1, x=0, ch=3, c=1 -> idx = 4 (127i8).
                let wrap_got = exec_at(
                    &l,
                    &info,
                    shape32,
                    &sample,
                    [0x8000_0000, 1, 0, 1],
                    &format!("{label} wrap32-in-bounds"),
                );
                assert_eq!(wrap_got, sample[4], "{label} 32-bit wrap into bounds");
            }
        }
    }

    // Native out-of-bounds panic parity via `catch_unwind`:
    // idx == len, idx > len, empty len == 0, and wrapping-like overflow past len.
    let empty_t = QTensor::new([0, 2, 2, 1], vec![], 0);
    let empty_f = Filter {
        shape: [0, 2, 2, 1],
        data: vec![],
    };
    for (desc, f) in [
        (
            "QTensor::at idx == len",
            Box::new(|| {
                tensor.at(2, 0, 0, 0);
            }) as Box<dyn FnOnce() + std::panic::UnwindSafe>,
        ),
        (
            "QTensor::at idx > len",
            Box::new(|| {
                tensor.at(3, 1, 0, 2);
            }),
        ),
        (
            "QTensor::at empty len == 0",
            Box::new(|| {
                empty_t.at(0, 0, 0, 0);
            }),
        ),
        (
            "Filter::at idx == len",
            Box::new(|| {
                filter.at(2, 0, 0, 0);
            }),
        ),
        (
            "Filter::at idx > len",
            Box::new(|| {
                filter.at(4, 0, 0, 1);
            }),
        ),
        (
            "Filter::at empty len == 0",
            Box::new(|| {
                empty_f.at(0, 0, 0, 0);
            }),
        ),
    ] {
        assert!(catch_unwind(f).is_err(), "{desc}: native must panic OOB");
    }
    // Confirm the RV32IM 32-bit wrapping OOB index (`0xFFFF_FFFF + 1` -> wraps to 0, vs `idx == len`)
    // violates the guarded panic precondition when `idx_u32 >= len`.
    let oob_u32 = |shape: [u32; 4], [b, y, x, c]: [u32; 4], len: u32| -> bool {
        let idx = b
            .wrapping_mul(shape[1])
            .wrapping_add(y)
            .wrapping_mul(shape[2])
            .wrapping_add(x)
            .wrapping_mul(shape[3])
            .wrapping_add(c);
        idx >= len
    };
    assert!(oob_u32(shape32, [2, 0, 0, 0], 12));
    assert!(oob_u32(shape32, [0, 0, 0, 12], 12));
    assert!(oob_u32([0, 2, 2, 1], [0, 0, 0, 0], 0));
    assert!(oob_u32([2, 2, 1, 3], [0x8000_0000, 0, 0, 12], 12));
}

#[test]
fn qconv_at_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let qsym = qconv_at_ir::qtensor_at(ir);
    let qinfo = qconv_at_ir::inspect(ir, &qsym);
    let qspec = qinfo.spec();

    // All 33 real-IR near misses must be refused by the lifter with specific reasons.
    let misses = qconv_at_ir::near_misses(ir);
    assert_eq!(misses.len(), 33);
    for m in &misses {
        let opts: Vec<(&str, u32)> = m
            .spec
            .as_deref()
            .map(|s| vec![(s, m.cap)])
            .unwrap_or_default();
        let e = recant_lift::lift_with(&m.ir, &qsym, &opts)
            .expect_err(&format!("lifter must refuse near miss `{}`", m.what));
        let msg = e.to_string();
        assert!(
            msg.contains(m.lifter),
            "near miss `{}`: expected `{}` in `{msg}`",
            m.what,
            m.lifter
        );
    }

    // Multiple field-slice declarations on the same struct region must be refused.
    let alt_spec = format!("{}@0:{}", qinfo.self_param, qinfo.len_off);
    let dup_err = recant_lift::lift_with(ir, &qsym, &[(&qspec, 16), (&alt_spec, 16)])
        .expect_err("multiple field-slice declarations on same region must be refused")
        .to_string();
    assert!(
        dup_err.contains("multiple field-slice declarations"),
        "unexpected multi-decl error: {dup_err}"
    );
    let same_dup_err = recant_lift::lift_with(ir, &qsym, &[(&qspec, 16), (&qspec, 16)])
        .expect_err("duplicate field-slice key must be refused")
        .to_string();
    assert!(
        same_dup_err.contains("duplicate field-slice capacity"),
        "unexpected dup-key error: {same_dup_err}"
    );

    // All 6 real-IR semantic mutants must lift cleanly and disagree with native Rust.
    let muts = qconv_at_ir::mutants(ir);
    assert_eq!(muts.len(), 6);
    let data: Vec<i8> = (0..16).map(|i| (i as i8) * 7 - 50).collect();
    // Use h=2, w=2, ch=2 (or h=2, w=4, ch=1 so h != w catches swapped h/w!).
    let shape_u = [2usize, 2, 4, 1];
    let shape32 = [2u32, 2, 4, 1];
    let tensor = QTensor::new(shape_u, data.clone(), 0);
    let filter = Filter {
        shape: shape_u,
        data: data.clone(),
    };
    let coords = [1u32, 1, 2, 0];
    let mut_data_c: Vec<i8> = (0..12).map(|i| (i as i8) * 5 - 30).collect();
    let shape_c = [1usize, 2, 2, 3];
    let shape_c32 = [1u32, 2, 2, 3];
    let tensor_c = QTensor::new(shape_c, mut_data_c.clone(), 0);
    let fsym = qconv_at_ir::filter_at(ir);
    let finfo = qconv_at_ir::inspect(ir, &fsym);
    for m in &muts {
        let l = recant_lift::lift_with(&m.ir, &m.sym, &[(&m.spec, 16)])
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        let info = if m.is_filter { &finfo } else { &qinfo };
        let (sh, sh32, dt, co, native) = if m.what.contains("+ c") {
            (
                shape_c,
                shape_c32,
                &mut_data_c,
                [0u32, 1, 0, 2],
                tensor_c.at(0, 1, 0, 2),
            )
        } else if m.is_filter {
            (shape_u, shape32, &data, coords, filter.at(1, 1, 2, 0))
        } else {
            (shape_u, shape32, &data, coords, tensor.at(1, 1, 2, 0))
        };
        let _ = sh;
        let got = exec_at(&l, info, sh32, dt, co, m.what);
        assert_ne!(got, native, "mutant `{}` must disagree with native", m.what);
    }
}
