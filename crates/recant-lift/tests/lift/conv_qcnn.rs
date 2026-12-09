//! Real-IR lift, `dbg0`/`dbg2` parity, bit-exact R-MIR & PISA-T forward and
//! backward execution, native panic parity, dual-reader near-miss refusal, and
//! semantic mutant disagreement tests for untouched production
//! `recant_workloads::qconv::Conv2dParams::output_size`,
//! `recant_workloads::qcnn::weight`, and `recant_workloads::qcnn::bias`.

use crate::conv_qcnn_ir::{self, OutputSizeInfo, TargetFn};
use crate::{conv_qcnn_near, key_gen_ir};
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::qcnn;
use recant_workloads::qconv::Conv2dParams;
use std::panic::catch_unwind;

fn whole_dbg0() -> &'static str {
    conv_qcnn_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    conv_qcnn_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn build_params_mem(l: &Lifted, info: &OutputSizeInfo, p: &Conv2dParams) -> Vec<u32> {
    let w = l.memory.as_ref().expect("output_size wrapped memory");
    assert_eq!(w.memory.arrays.len(), 1);
    let arr = &w.memory.arrays[0];
    assert_eq!((arr.base, arr.bytes, arr.width), (0, 24, 32));
    assert_eq!(w.msize(), 6);
    let mut mem = vec![0u32; w.msize() as usize];
    mem[(info.pad_top_off / 4) as usize] = p.pad[0] as u32;
    mem[(info.pad_bottom_off / 4) as usize] = p.pad[1] as u32;
    mem[(info.pad_left_off / 4) as usize] = p.pad[2] as u32;
    mem[(info.pad_right_off / 4) as usize] = p.pad[3] as u32;
    mem[(info.stride_h_off / 4) as usize] = p.stride[0] as u32;
    mem[(info.stride_w_off / 4) as usize] = p.stride[1] as u32;
    mem
}

fn run_output_size(
    l: &Lifted,
    c: &Checked,
    pisa: Option<&Compiled>,
    info: &OutputSizeInfo,
    p: &Conv2dParams,
    dims: [u32; 4],
    label: &str,
) -> [u32; 2] {
    let w = l.memory.as_ref().expect("wrapped memory");
    let mem = build_params_mem(l, info, p);
    let mut start = w.store(l, &dims);
    let vars = start.len();
    start.extend_from_slice(&mem);

    let got = run(c, Dir::Forward, FUEL, 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd interp"
    );
    assert_eq!(&got[vars..], &mem[..], "{label} readonly mem unchanged");
    assert_eq!(&got[..dims.len()], &dims[..], "{label} scalar inputs kept");

    let outs: Vec<usize> = l
        .outputs
        .iter()
        .map(|&o| w.var(l, o).expect("out var"))
        .collect();
    let loaded: Vec<(usize, u32)> = w
        .inputs
        .iter()
        .copied()
        .zip(
            w.memory
                .words
                .iter()
                .map(|x| mem[(w.memory.arrays[x.array].base + x.index) as usize]),
        )
        .collect();
    for (k, &v) in got[..vars].iter().enumerate().skip(dims.len()) {
        match (loaded.iter().find(|(i, _)| *i == k), outs.contains(&k)) {
            (Some(&(_, want)), _) => assert_eq!(v, want, "{label} loaded word {k}"),
            (None, false) => assert_eq!(v, 0, "{label} ancilla {k} cleared"),
            _ => {}
        }
    }
    if let Some(b) = pisa {
        for (from, to, dir) in [
            (&start, &got, EmuDir::Forward),
            (&got, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => assert_eq!(&m, to, "{label} emu {dir:?}"),
                o => panic!("{label} emu {dir:?}: {o:?}"),
            }
        }
    }
    [got[outs[0]], got[outs[1]]]
}

fn run_scalar(
    l: &Lifted,
    c: &Checked,
    pisa: Option<&Compiled>,
    inputs: &[u32],
    label: &str,
) -> Vec<u32> {
    let start = l.store(inputs);
    let end = run(c, Dir::Forward, l.fuel(), 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(c, Dir::Backward, l.fuel(), 64, &end),
        Ok(start.clone()),
        "{label} bwd interp"
    );
    assert_eq!(&end[..inputs.len()], inputs, "{label} inputs unchanged");
    for (k, &w) in end.iter().enumerate().skip(inputs.len()) {
        assert!(l.outputs.contains(&k) || w == 0, "{label} ancilla {k}");
    }
    if let Some(p) = pisa {
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 10_000_000) {
                Outcome::Done(got) => assert_eq!(&got, to, "{label} emu {dir:?}"),
                other => panic!("{label} emu {dir:?}: {other:?}"),
            }
        }
    }
    l.outputs.iter().map(|&k| end[k]).collect()
}

/// Exact RV32IM 32-bit `usize` reference for `qcnn::weight`.
fn weight_rv32(layer: u32, i: u32) -> i8 {
    let num = 37u32
        .wrapping_mul(i)
        .wrapping_add(11u32.wrapping_mul(layer));
    ((num % 251) as i32 - 125) as i8
}

/// Exact RV32IM 32-bit `usize` reference for `qcnn::bias`.
fn bias_rv32(layer: u32, o: u32) -> i32 {
    let num = 97u32
        .wrapping_mul(o)
        .wrapping_add(13u32.wrapping_mul(layer));
    (((num % 201) as i32) - 100).wrapping_mul(20)
}

/// Exact RV32IM 32-bit `usize` reference for `Conv2dParams::output_size`.
fn output_size_rv32(p: &Conv2dParams, dims: [u32; 4]) -> [u32; 2] {
    let [h, w, kh, kw] = dims;
    let ph = h
        .wrapping_add(p.pad[0] as u32)
        .wrapping_add(p.pad[1] as u32);
    let pw = w
        .wrapping_add(p.pad[2] as u32)
        .wrapping_add(p.pad[3] as u32);
    assert!(ph >= kh && pw >= kw);
    assert!(p.stride[0] > 0 && p.stride[1] > 0);
    [
        (ph.wrapping_sub(kh) / (p.stride[0] as u32)).wrapping_add(1),
        (pw.wrapping_sub(kw) / (p.stride[1] as u32)).wrapping_add(1),
    ]
}

fn output_size_cases() -> Vec<(Conv2dParams, [u32; 4], bool)> {
    vec![
        // Exact CNN layers (CONV1_PARAMS, CONV2_PARAMS).
        (qcnn::CONV1_PARAMS, [16, 16, 3, 3], true),
        (qcnn::CONV2_PARAMS, [8, 8, 3, 3], true),
        // Strides 1, 2, 3, 5, 7 with zero and asymmetric padding.
        (
            Conv2dParams {
                stride: [1, 1],
                pad: [0, 0, 0, 0],
            },
            [5, 7, 3, 4],
            true,
        ),
        (
            Conv2dParams {
                stride: [2, 3],
                pad: [1, 0, 2, 1],
            },
            [10, 11, 3, 5],
            true,
        ),
        (
            Conv2dParams {
                stride: [3, 5],
                pad: [2, 3, 0, 4],
            },
            [19, 23, 4, 7],
            true,
        ),
        (
            Conv2dParams {
                stride: [5, 7],
                pad: [4, 1, 3, 2],
            },
            [31, 40, 5, 6],
            true,
        ),
        (
            Conv2dParams {
                stride: [7, 2],
                pad: [0, 6, 5, 0],
            },
            [15, 9, 7, 3],
            true,
        ),
        // Exact kernel == padded boundaries -> output [1, 1].
        (
            Conv2dParams {
                stride: [1, 1],
                pad: [0, 0, 0, 0],
            },
            [3, 3, 3, 3],
            true,
        ),
        (
            Conv2dParams {
                stride: [7, 5],
                pad: [1, 2, 0, 1],
            },
            [1, 2, 4, 3],
            true,
        ),
        // Odd / non-divisible remainders.
        (
            Conv2dParams {
                stride: [3, 7],
                pad: [1, 1, 2, 0],
            },
            [10, 18, 2, 4],
            true,
        ),
        // Large dimensions right up to u32::MAX without wrapping (matches 64-bit native).
        (
            Conv2dParams {
                stride: [1, 7],
                pad: [2, 1, 0, 2],
            },
            [u32::MAX - 3, u32::MAX - 2, 1, 3],
            true,
        ),
        (
            Conv2dParams {
                stride: [5, 3],
                pad: [1, 0, 1, 1],
            },
            [u32::MAX - 1, u32::MAX - 2, 10, 5],
            true,
        ),
        // 32-bit u32 wrap boundary without panic (RV32IM usize == u32 wrapping add).
        (
            Conv2dParams {
                stride: [2, 3],
                pad: [5, 1, 4, 2],
            },
            [u32::MAX, u32::MAX - 1, 3, 2],
            false,
        ),
    ]
}

#[test]
fn conv_output_size_and_qcnn_lift_identical_and_match_native() {
    let (m, t) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());

    // 1. Conv2dParams::output_size (inc=1 dbg0/dbg2 AND outer-env dbg0/dbg2).
    let os0 = conv_qcnn_ir::output_size_sym(ir0);
    let os2 = conv_qcnn_ir::output_size_sym(ir2);
    let info0 = conv_qcnn_ir::inspect_output_size(ir0, &os0);
    let l_os0 = recant_lift::lift(ir0, &os0).expect("output_size dbg0");
    let l_os2 = recant_lift::lift(ir2, &os2).expect("output_size dbg2");
    assert_eq!(l_os0.inputs, [32; 10], "4 scalars + 6 self words");
    assert_eq!(l_os0.out_widths, [32, 32], "sret([8 x i8]) -> [usize; 2]");
    assert_eq!(l_os0.panics.len(), 3, "3 guarded panics via 2 panic blocks");
    assert!(
        l_os0.panics.iter().all(|p| p.callee.contains("panic_fmt")),
        "all panics call panic_fmt"
    );
    assert_eq!(l_os2.module, l_os0.module, "output_size dbg2 == dbg0");
    let w_os0 = l_os0.memory.as_ref().expect("output_size memory");
    let w_os2 = l_os2.memory.as_ref().expect("output_size memory dbg2");
    assert_eq!(
        w_os2.module, w_os0.module,
        "output_size wrapped dbg2 == dbg0"
    );
    assert_eq!(w_os0.memory.words.iter().filter(|x| x.stored).count(), 0);
    let c_os0 = recant_mir::wf::check(&w_os0.module).expect("checked");
    assert_eq!(recant_mir::park::check(&c_os0), Ok(()), "0 Burn");
    assert!(!crate::support::has_burn(&w_os0.module), "0 Burn");
    let p_os0 = recant_backend::compile_mem(&c_os0, w_os0.msize()).expect("pisa");
    let c_os2 = recant_mir::wf::check(&w_os2.module).expect("checked dbg2");
    let p_os2 = recant_backend::compile_mem(&c_os2, w_os2.msize()).expect("pisa dbg2");
    assert_eq!(
        p_os2.program.machine.prog, p_os0.program.machine.prog,
        "output_size PISA-T dbg2 == dbg0"
    );

    for (tag, raw) in [
        ("outer-dbg0", key_gen_ir::ir(m, t)),
        ("outer-dbg2", key_gen_ir::ir_dbg2(m, t)),
    ] {
        let sym = conv_qcnn_ir::output_size_sym(raw);
        let sliced = key_gen_ir::slice(raw, &[sym.as_str()]);
        let lo = recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("{tag}: {e}"));
        assert_eq!(lo.module, l_os0.module, "{tag} R-MIR matches inc1");
        let wo = lo.memory.as_ref().expect("outer mem");
        let co = recant_mir::wf::check(&wo.module).expect("outer checked");
        let po = recant_backend::compile_mem(&co, wo.msize()).expect("outer pisa");
        assert_eq!(
            po.program.machine.prog, p_os0.program.machine.prog,
            "{tag} PISA-T"
        );
    }

    for (idx, (p, dims, native_ok)) in output_size_cases().into_iter().enumerate() {
        let got = run_output_size(
            &l_os0,
            &c_os0,
            Some(&p_os0),
            &info0,
            &p,
            dims,
            &format!("output_size case={idx}"),
        );
        let want32 = output_size_rv32(&p, dims);
        assert_eq!(got, want32, "output_size rv32 case={idx}");
        if native_ok {
            let [nh, nw] = p.output_size(
                dims[0] as usize,
                dims[1] as usize,
                dims[2] as usize,
                dims[3] as usize,
            );
            assert_eq!(got, [nh as u32, nw as u32], "output_size native case={idx}");
        }
    }

    // Verify all 3 panic guards fire natively on invalid inputs.
    for (desc, p, dims) in [
        ("ph < kh", qcnn::CONV1_PARAMS, [0usize, 8, 3, 3]),
        ("pw < kw", qcnn::CONV1_PARAMS, [8, 0, 3, 3]),
        (
            "stride[0] == 0",
            Conv2dParams {
                stride: [0, 1],
                pad: [0; 4],
            },
            [8, 8, 3, 3],
        ),
        (
            "stride[1] == 0",
            Conv2dParams {
                stride: [1, 0],
                pad: [0; 4],
            },
            [8, 8, 3, 3],
        ),
    ] {
        assert!(
            catch_unwind(|| p.output_size(dims[0], dims[1], dims[2], dims[3])).is_err(),
            "{desc}: native output_size must panic"
        );
    }

    // 2. qcnn::weight and qcnn::bias (dbg0 and dbg2 identical).
    let wt0 = conv_qcnn_ir::weight_sym(ir0);
    let wt2 = conv_qcnn_ir::weight_sym(ir2);
    let l_wt0 = recant_lift::lift(ir0, &wt0).expect("weight dbg0");
    let l_wt2 = recant_lift::lift(ir2, &wt2).expect("weight dbg2");
    assert_eq!(l_wt0.inputs, [32, 32]);
    assert_eq!(l_wt0.out_widths, [8]);
    assert!(l_wt0.panics.is_empty() && l_wt0.memory.is_none());
    assert_eq!(l_wt2.module, l_wt0.module, "weight dbg2 == dbg0");
    assert!(!crate::support::has_burn(&l_wt0.module), "weight 0 Burn");
    let c_wt0 = l_wt0.checked().expect("weight checked");
    let p_wt0 = recant_backend::compile(&c_wt0).expect("weight pisa");
    let p_wt2 = recant_backend::compile(&l_wt2.checked().expect("wt2")).expect("wt2 pisa");
    assert_eq!(p_wt2.program.machine.prog, p_wt0.program.machine.prog);

    let bs0 = conv_qcnn_ir::bias_sym(ir0);
    let bs2 = conv_qcnn_ir::bias_sym(ir2);
    let l_bs0 = recant_lift::lift(ir0, &bs0).expect("bias dbg0");
    let l_bs2 = recant_lift::lift(ir2, &bs2).expect("bias dbg2");
    assert_eq!(l_bs0.inputs, [32, 32]);
    assert_eq!(l_bs0.out_widths, [32]);
    assert!(l_bs0.panics.is_empty() && l_bs0.memory.is_none());
    assert_eq!(l_bs2.module, l_bs0.module, "bias dbg2 == dbg0");
    assert!(!crate::support::has_burn(&l_bs0.module), "bias 0 Burn");
    let c_bs0 = l_bs0.checked().expect("bias checked");
    let p_bs0 = recant_backend::compile(&c_bs0).expect("bias pisa");
    let p_bs2 = recant_backend::compile(&l_bs2.checked().expect("bs2")).expect("bs2 pisa");
    assert_eq!(p_bs2.program.machine.prog, p_bs0.program.machine.prog);

    let probe_vals: &[u32] = &[
        0,
        1,
        2,
        3,
        200,
        201,
        202,
        250,
        251,
        252,
        10_000,
        0x8000_0000,
        u32::MAX - 1,
        u32::MAX,
    ];
    for &layer in probe_vals {
        for &idx in probe_vals {
            let wt_out = run_scalar(&l_wt0, &c_wt0, Some(&p_wt0), &[layer, idx], "weight");
            assert!(wt_out[0] < 256, "i8 output fits in low byte");
            let got_w = wt_out[0] as u8 as i8;
            let want_w = weight_rv32(layer, idx);
            assert!((-125..=125).contains(&got_w));
            assert_eq!(got_w, want_w, "weight rv32 ({layer}, {idx})");
            if u64::from(idx) * 37 + u64::from(layer) * 11 <= u64::from(u32::MAX) {
                assert_eq!(
                    got_w,
                    qcnn::weight(layer as usize, idx as usize),
                    "weight native ({layer}, {idx})"
                );
            }

            let bs_out = run_scalar(&l_bs0, &c_bs0, Some(&p_bs0), &[layer, idx], "bias");
            let got_b = bs_out[0] as i32;
            let want_b = bias_rv32(layer, idx);
            assert!((-2000..=2000).contains(&got_b));
            assert_eq!(got_b, want_b, "bias rv32 ({layer}, {idx})");
            if u64::from(idx) * 97 + u64::from(layer) * 13 <= u64::from(u32::MAX) {
                assert_eq!(
                    got_b,
                    qcnn::bias(layer as usize, idx as usize),
                    "bias native ({layer}, {idx})"
                );
            }
        }
    }
}

#[test]
fn conv_qcnn_near_misses_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let misses = conv_qcnn_near::near_misses(ir);
    assert_eq!(misses.len(), 37);
    for m in &misses {
        let e = recant_lift::lift(&m.ir, &m.sym)
            .expect_err(&format!("lifter must refuse `{}`", m.what));
        let msg = e.to_string();
        assert!(
            msg.contains(m.lifter),
            "near miss `{}`: expected `{}` in `{msg}`",
            m.what,
            m.lifter
        );
    }

    let os_sym = conv_qcnn_ir::output_size_sym(ir);
    let info = conv_qcnn_ir::inspect_output_size(ir, &os_sym);
    let os_probes = [
        (
            Conv2dParams {
                stride: [2, 3],
                pad: [1, 2, 0, 1],
            },
            [11u32, 17, 3, 5],
        ),
        (
            Conv2dParams {
                stride: [3, 5],
                pad: [2, 0, 1, 3],
            },
            [19, 25, 4, 6],
        ),
    ];
    let qcnn_probes = [(1u32, 1u32), (2, 7), (3, 19), (0, 251), (1, 201)];

    let muts = conv_qcnn_ir::mutants(ir);
    assert_eq!(muts.len(), 11);
    for m in &muts {
        let l = recant_lift::lift(&m.ir, &m.sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        let differs = match m.target {
            TargetFn::OutputSize => {
                let w = l.memory.as_ref().expect("mem");
                let c = recant_mir::wf::check(&w.module).expect("checked");
                os_probes.iter().any(|(p, dims)| {
                    run_output_size(&l, &c, None, &info, p, *dims, m.what)
                        != output_size_rv32(p, *dims)
                })
            }
            TargetFn::Weight => {
                let c = l.checked().expect("checked");
                qcnn_probes.iter().any(|&(layer, i)| {
                    run_scalar(&l, &c, None, &[layer, i], m.what)[0] as u8 as i8
                        != weight_rv32(layer, i)
                })
            }
            TargetFn::Bias => {
                let c = l.checked().expect("checked");
                qcnn_probes.iter().any(|&(layer, o)| {
                    run_scalar(&l, &c, None, &[layer, o], m.what)[0] as i32 != bias_rv32(layer, o)
                })
            }
        };
        assert!(differs, "mutant `{}` must disagree with native", m.what);
    }

    // Panic-guard inversion mutants lift cleanly with the same 3 panics.
    let pg = conv_qcnn_ir::panic_guard_mutants(ir);
    assert_eq!(pg.len(), 2);
    for m in &pg {
        let l = recant_lift::lift(&m.ir, &m.sym)
            .unwrap_or_else(|e| panic!("panic mutant `{}` must lift: {e}", m.what));
        assert_eq!(l.panics.len(), 3, "{}", m.what);
    }
}
