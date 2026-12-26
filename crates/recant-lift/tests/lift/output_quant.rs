//! Real-IR lift, execution, native parity, out-of-bounds panic parity,
//! near-miss refusal, semantic mutant, and `core.bend` tests for untouched
//! production `recant_workloads::qgemm::OutputQuant::channel` and
//! `recant_workloads::qgemm::OutputQuant::apply` on RV32IM
//! (`debuginfo=0` and `debuginfo=2`, #1488).

use crate::{key_gen_ir, output_quant_ir, output_quant_near};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::qgemm::{OutputQuant, TILE_REQUANT};
use recant_workloads::quant::{Activation, Requant};
use std::panic::catch_unwind;

fn whole_dbg0() -> &'static str {
    output_quant_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    output_quant_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// Build data memory for `OutputQuant::channel` or `OutputQuant::apply`:
/// struct region words at `arrays[0]` (populated strictly at structurally
/// discovered byte offsets) followed by the disjoint virtual `2 * cap`-word
/// `i32` field-slice array at `arrays[1]` (`[multiplier, shift]` per `Requant`).
fn build_mem(l: &Lifted, info: &output_quant_ir::OqInfo, oq: &OutputQuant<'_>) -> Vec<u32> {
    let w = l.memory.as_ref().expect("wrapped memory");
    let struct_arr = &w.memory.arrays[0];
    let slice_arr = &w.memory.arrays[1];
    assert_eq!(struct_arr.base, 0);
    assert!(!struct_arr.slice);
    assert!(slice_arr.slice);
    assert_eq!(slice_arr.width, 32);
    assert!(
        slice_arr.base >= struct_arr.len(),
        "virtual wide slice must be disjoint from struct region"
    );
    assert!(
        (oq.requant.len() as u32) * 8 <= slice_arr.bytes,
        "requant len {} exceeds placed capacity {}",
        oq.requant.len(),
        slice_arr.bytes / 8
    );

    let unit = struct_arr.width / 8;
    let mut mem = vec![0u32; w.msize() as usize];
    mem[(info.len_off / unit) as usize] = oq.requant.len() as u32;
    if let Some(off) = info.zero_point_off {
        mem[(off / unit) as usize] = u32::from(oq.zero_point as u8);
    }
    if let Some(off) = info.act_min_off {
        mem[(off / unit) as usize] = u32::from(oq.act.min as u8);
    }
    if let Some(off) = info.act_max_off {
        mem[(off / unit) as usize] = u32::from(oq.act.max as u8);
    }
    let base = slice_arr.base as usize;
    for (i, rq) in oq.requant.iter().enumerate() {
        mem[base + 2 * i] = rq.multiplier as u32;
        mem[base + 2 * i + 1] = rq.shift as u32;
    }
    mem
}

/// Run lifted `OutputQuant::{channel, apply}` forward & backward on R-MIR and
/// compiled PISA-T, checking read-only memory preservation and returning the
/// final state vector.
fn exec_oq(
    l: &Lifted,
    info: &output_quant_ir::OqInfo,
    oq: &OutputQuant<'_>,
    args: &[u32],
    label: &str,
) -> (Vec<u32>, Vec<u32>) {
    let w = l.memory.as_ref().expect("wrapped memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let mem = build_mem(l, info, oq);
    let mut start = w.store(l, args);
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
        "{label}: read-only struct and field-slice memory must stay unchanged"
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
    (start, got)
}

fn sample_requants() -> [Requant; 6] {
    [
        TILE_REQUANT[0],
        TILE_REQUANT[1],
        TILE_REQUANT[2],
        TILE_REQUANT[3],
        Requant {
            multiplier: i32::MAX,
            shift: 0,
        },
        Requant {
            multiplier: 1 << 30,
            shift: 3,
        },
    ]
}

#[test]
fn output_quant_channel_and_apply_lift_and_match_native_across_dbg0_and_dbg2() {
    let rqs = sample_requants();
    let one = [Requant {
        multiplier: 1_518_500_250,
        shift: -4,
    }];
    let oq_one = OutputQuant {
        requant: &one,
        zero_point: -12,
        act: Activation::relu(-12),
    };
    let oq_many_none = OutputQuant {
        requant: &rqs[..4],
        zero_point: 17,
        act: Activation::NONE,
    };
    let oq_many_bounds = OutputQuant {
        requant: &rqs,
        zero_point: -5,
        act: Activation { min: -30, max: 50 },
    };

    for (dbg_tag, ir) in [("dbg0", whole_dbg0()), ("dbg2", whole_dbg2())] {
        // --- OutputQuant::channel ---
        let csym = output_quant_ir::channel_sym(ir);
        let cinfo = output_quant_ir::inspect(ir, &csym);
        let cspec = cinfo.spec();
        for (cap, want_slots) in [(16u32, 32u32), (6u32, 16u32), (1u32, 2u32)] {
            let label = format!("{dbg_tag} channel cap={cap}");
            let l = recant_lift::lift_with(ir, &csym, &[(&cspec, cap)])
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            assert_eq!(l.inputs, [32, 32], "{label} inputs");
            assert_eq!(l.out_widths, [32, 32], "{label} out_widths");
            assert_eq!(l.outputs.len(), 2, "{label} outputs");
            assert_eq!(l.panics.len(), 1, "{label} guarded panic");
            assert!(l.panics[0].callee.contains("panic_bounds_check"));
            assert_eq!(l.slices.len(), 1);
            assert_eq!(l.slices[0].ptr, cspec);
            assert_eq!(l.slices[0].len, cinfo.len_ssa);
            assert_eq!(l.slices[0].capacity, cap);

            let w = l.memory.as_ref().expect("wrapped memory");
            assert_eq!(w.memory.arrays.len(), 2);
            assert_eq!(w.memory.arrays[1].len(), cap * 2);
            assert_eq!(w.memory.arrays[1].slot_len(), Some(want_slots));
            assert_eq!(w.memory.words.iter().filter(|x| x.stored).count(), 0);
            let c = recant_mir::wf::check(&w.module).expect("checked");
            assert_eq!(recant_mir::park::check(&c), Ok(()), "{label}: 0 Burn");
            assert!(
                recant_ast::lower::lower(&w.program).is_ok(),
                "{label}: lowers to core.bend"
            );

            // Single-element [one] per-tensor broadcast works for ANY j (including j >= 1!).
            for j in [0u32, 1, 7, 1024, u32::MAX] {
                let (_, got) = exec_oq(&l, &cinfo, &oq_one, &[j], &label);
                let rq = oq_one.channel(j as usize);
                assert_eq!(
                    got[l.outputs[0]] as i32, rq.multiplier,
                    "{label} one m j={j}"
                );
                assert_eq!(got[l.outputs[1]] as i32, rq.shift, "{label} one s j={j}");
            }
            if cap >= 6 {
                for j in 0..rqs.len() {
                    let (_, got) = exec_oq(&l, &cinfo, &oq_many_bounds, &[j as u32], &label);
                    let rq = oq_many_bounds.channel(j);
                    assert_eq!(
                        got[l.outputs[0]] as i32, rq.multiplier,
                        "{label} many m j={j}"
                    );
                    assert_eq!(got[l.outputs[1]] as i32, rq.shift, "{label} many s j={j}");
                }
            }
        }

        // --- OutputQuant::apply ---
        let asym = output_quant_ir::apply_sym(ir);
        let ainfo = output_quant_ir::inspect(ir, &asym);
        let aspec = ainfo.spec();
        for (cap, want_slots) in [(16u32, 32u32), (6u32, 16u32), (1u32, 2u32)] {
            let label = format!("{dbg_tag} apply cap={cap}");
            let l = recant_lift::lift_with(ir, &asym, &[(&aspec, cap)])
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            assert_eq!(l.inputs, [32, 32, 32, 8, 8, 8], "{label} inputs");
            assert_eq!(l.out_widths, [8], "{label} out_widths");
            assert_eq!(l.outputs.len(), 1);
            assert_eq!(l.panics.len(), 2, "{label} bounds + clamp panics");
            assert_eq!(l.callees.len(), 1, "{label} mbqm scall");
            assert_eq!(l.callees[0].lifted.panics.len(), 3);
            assert_eq!(l.slices.len(), 1);
            assert_eq!(l.slices[0].ptr, aspec);
            assert_eq!(l.slices[0].len, ainfo.len_ssa);
            assert_eq!(l.slices[0].capacity, cap);

            let w = l.memory.as_ref().expect("wrapped memory");
            assert_eq!(w.memory.arrays.len(), 2);
            assert_eq!(w.memory.arrays[1].len(), cap * 2);
            assert_eq!(w.memory.arrays[1].slot_len(), Some(want_slots));
            assert_eq!(w.memory.words.iter().filter(|x| x.stored).count(), 0);
            let c = recant_mir::wf::check(&w.module).expect("checked");
            assert_eq!(recant_mir::park::check(&c), Ok(()), "{label}: 0 Burn");
            assert!(
                recant_ast::lower::lower(&w.program).is_ok(),
                "{label}: lowers to core.bend"
            );

            // Per-tensor [one] broadcast across saturation, negative, zero, ties, and arbitrary j.
            for (acc, j) in [
                (0i32, 0u32),
                (-1, 5),
                (1, 99),
                (17, 0),
                (-17, 42),
                (100_000, 3),
                (-100_000, 7),
                (i32::MAX, 0),
                (i32::MIN, 1),
            ] {
                let (_, got) = exec_oq(&l, &ainfo, &oq_one, &[acc as u32, j], &label);
                let raw = got[l.outputs[0]];
                assert!(raw < 256, "{label}: i8 output word {raw} < 256");
                assert_eq!(
                    raw as u8 as i8,
                    oq_one.apply(acc, j as usize),
                    "{label} one acc={acc} j={j}"
                );
            }

            if cap >= 6 {
                // Per-channel TILE_REQUANT + positive shift + saturation + ties + custom bounds.
                for (oq, j, accs) in [
                    (
                        &oq_many_none,
                        0usize,
                        &[-200_000i32, -256, -1, 0, 1, 256, 200_000][..],
                    ),
                    (&oq_many_none, 1, &[-50_000, -18, 0, 18, 50_000]),
                    (&oq_many_none, 2, &[i32::MIN, -12345, 0, 12345, i32::MAX]),
                    (&oq_many_none, 3, &[-10_000, -1, 0, 1, 10_000]),
                    (
                        &oq_many_bounds,
                        4,
                        &[i32::MIN, -100, -1, 0, 1, 100, i32::MAX],
                    ),
                    (&oq_many_bounds, 5, &[-1_000, -18, 0, 18, 1_000]),
                ] {
                    for &acc in accs {
                        let (_, got) = exec_oq(&l, &ainfo, oq, &[acc as u32, j as u32], &label);
                        let raw = got[l.outputs[0]];
                        assert!(raw < 256);
                        assert_eq!(
                            raw as u8 as i8,
                            oq.apply(acc, j),
                            "{label} many acc={acc} j={j}"
                        );
                    }
                }
            }
        }
    }

    // Outer-environment whole-crate IR (`CARGO_INCREMENTAL=0` or `1`) always
    // emits `OutputQuant::apply` (and `channel` when incremental is enabled).
    for (tag, raw) in [
        (
            "outer-dbg0",
            key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR")),
        ),
        (
            "outer-dbg2",
            key_gen_ir::ir_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR")),
        ),
    ] {
        let asym = output_quant_ir::apply_sym(raw);
        let msym = output_quant_ir::multiplier_sym(raw);
        let csym = output_quant_ir::try_channel_sym(raw);
        let mut keep = vec![asym.as_str(), msym.as_str()];
        if let Some(ref c) = csym {
            keep.push(c.as_str());
        }
        let sliced = key_gen_ir::slice(raw, &keep);
        let ainfo = output_quant_ir::inspect(&sliced, &asym);
        let l = recant_lift::lift_with(&sliced, &asym, &[(&ainfo.spec(), 16)])
            .unwrap_or_else(|e| panic!("{tag} apply: {e}"));
        let (_, got) = exec_oq(&l, &ainfo, &oq_many_none, &[(-18i32) as u32, 1], tag);
        assert_eq!(got[l.outputs[0]] as u8 as i8, oq_many_none.apply(-18, 1));
        if let Some(csym) = csym {
            let cinfo = output_quant_ir::inspect(&sliced, &csym);
            let lc = recant_lift::lift_with(&sliced, &csym, &[(&cinfo.spec(), 16)])
                .unwrap_or_else(|e| panic!("{tag} channel: {e}"));
            let (_, gotc) = exec_oq(&lc, &cinfo, &oq_many_none, &[1], tag);
            assert_eq!(
                gotc[lc.outputs[0]] as i32,
                oq_many_none.channel(1).multiplier
            );
        }
    }

    // Native panic parity via `catch_unwind`: empty slice, j == len, j > len, and act.min > act.max.
    let empty = OutputQuant {
        requant: &[],
        zero_point: 0,
        act: Activation::NONE,
    };
    let bad_act = OutputQuant {
        requant: &one,
        zero_point: 0,
        act: Activation { min: 10, max: -10 },
    };
    for (desc, f) in [
        (
            "channel empty len == 0",
            Box::new(|| {
                empty.channel(0);
            }) as Box<dyn FnOnce() + std::panic::UnwindSafe>,
        ),
        (
            "channel j == len",
            Box::new(|| {
                oq_many_none.channel(4);
            }),
        ),
        (
            "channel j > len",
            Box::new(|| {
                oq_many_none.channel(9);
            }),
        ),
        (
            "apply empty len == 0",
            Box::new(|| {
                empty.apply(0, 0);
            }),
        ),
        (
            "apply j == len",
            Box::new(|| {
                oq_many_none.apply(0, 4);
            }),
        ),
        (
            "apply act.min > act.max",
            Box::new(|| {
                bad_act.apply(0, 0);
            }),
        ),
    ] {
        assert!(catch_unwind(f).is_err(), "{desc}: native must panic");
    }
}

#[test]
fn output_quant_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let misses = output_quant_near::near_misses(ir);
    assert_eq!(misses.len(), 44);
    for m in &misses {
        let opts: Vec<(&str, u32)> = m
            .spec
            .as_deref()
            .map(|s| vec![(s, m.cap)])
            .unwrap_or_default();
        let e = recant_lift::lift_with(&m.ir, &m.sym, &opts)
            .expect_err(&format!("lifter must refuse near miss `{}`", m.what));
        let msg = e.to_string();
        assert!(
            msg.contains(m.lifter),
            "near miss `{}`: expected `{}` in `{msg}`",
            m.what,
            m.lifter
        );
    }

    // All 6 real-IR semantic mutants must lift cleanly and disagree with native Rust.
    let csym = output_quant_ir::channel_sym(ir);
    let asym = output_quant_ir::apply_sym(ir);
    let cinfo = output_quant_ir::inspect(ir, &csym);
    let ainfo = output_quant_ir::inspect(ir, &asym);
    let two_rqs = [
        Requant {
            multiplier: 1_518_500_250,
            shift: -4,
        },
        Requant {
            multiplier: 1_209_462_784,
            shift: -9,
        },
    ];
    let oq2 = OutputQuant {
        requant: &two_rqs,
        zero_point: 19,
        act: Activation::NONE,
    };

    let muts = output_quant_ir::mutants(ir);
    assert_eq!(muts.len(), 6);
    for m in &muts {
        let l = recant_lift::lift_with(&m.ir, &m.sym, &[(&m.spec, 16)])
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        if !m.is_apply {
            let (_, got) = exec_oq(&l, &cinfo, &oq2, &[1], m.what);
            let want = oq2.channel(1);
            let got_rq = (got[l.outputs[0]] as i32, got[l.outputs[1]] as i32);
            assert_ne!(
                got_rq,
                (want.multiplier, want.shift),
                "mutant `{}` must disagree with native",
                m.what
            );
        } else if m.what.contains("shift = multiplier") {
            // Multiplier 1_209_462_784 as shift fails mbqm's shift range check (Stop::Assert),
            // whereas native returns a valid i8!
            let w = l.memory.as_ref().expect("mem");
            let c = recant_mir::wf::check(&w.module).expect("checked");
            let mut start = w.store(&l, &[10_000u32, 1]);
            start.extend_from_slice(&build_mem(&l, &ainfo, &oq2));
            let res = run(&c, Dir::Forward, FUEL, 64, &start);
            assert!(res.is_err(), "mutant `{}` must fail shift assert", m.what);
        } else {
            let (_, got) = exec_oq(&l, &ainfo, &oq2, &[10_000u32, 1], m.what);
            let want = oq2.apply(10_000, 1);
            assert_ne!(
                got[l.outputs[0]] as u8 as i8, want,
                "mutant `{}` must disagree with native",
                m.what
            );
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn output_quant_runs_on_core_bend() {
    use recant_ast::corebend::{Exec, exec_all};
    use recant_ast::runs::Outcome as Core;

    let ir = whole_dbg0();
    let one = [TILE_REQUANT[0]];
    let oq_one = OutputQuant {
        requant: &one,
        zero_point: -5,
        act: Activation::relu(-5),
    };
    let oq_many = OutputQuant {
        requant: &TILE_REQUANT,
        zero_point: 12,
        act: Activation::NONE,
    };
    let core = include_str!("../../../../spec/core/core.bend");

    for (tag, sym, is_apply, cases) in [
        (
            "recant-lift-oq-channel",
            output_quant_ir::channel_sym(ir),
            false,
            vec![(&oq_one, vec![7u32]), (&oq_many, vec![2u32])],
        ),
        (
            "recant-lift-oq-apply",
            output_quant_ir::apply_sym(ir),
            true,
            vec![
                (&oq_one, vec![50_000u32, 7]),
                (&oq_many, vec![(-12_345i32) as u32, 2]),
            ],
        ),
    ] {
        let info = output_quant_ir::inspect(ir, &sym);
        let l = recant_lift::lift_with(ir, &sym, &[(&info.spec(), 4)]).expect(tag);
        let w = l.memory.as_ref().expect("mem");
        let prog = recant_ast::lower::lower(&w.program).expect("core terms");
        let (mut execs, mut want) = (Vec::new(), Vec::new());
        for (oq, args) in cases {
            let (start, end) = exec_oq(&l, &info, oq, &args, tag);
            let mk = |inverse, and_back, st: &[u32]| Exec {
                procs: prog.procs.clone(),
                prog: prog.prog.clone(),
                inverse,
                and_back,
                fuel: FUEL,
                budget: 64,
                start: st.to_vec(),
                vars: prog.vars,
            };
            execs.push(mk(false, true, &start));
            execs.push(mk(true, false, &end));
            want.push(vec![Core::Ok(end), Core::Ok(start.clone())]);
            want.push(vec![Core::Ok(start)]);
            let _ = is_apply;
        }
        assert_eq!(exec_all(core, &execs, tag).expect("Bend 2"), want, "{tag}");
    }
}
