//! Real-IR lift, forward/backward R-MIR + compiled PISA-T execution, native
//! parity, near-miss refusal, and semantic mutant tests for untouched
//! production `recant_workloads::iir::CascadeQ14::push` on RV32IM
//! (`debuginfo=0` and `debuginfo=2`, whole-crate and standalone, #1825).

use crate::{iir_push_ir, iir_push_near};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::iir::{BiquadQ14, CascadeQ14};

fn whole_dbg0() -> &'static str {
    iir_push_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    iir_push_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg0() -> &'static str {
    iir_push_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg2() -> &'static str {
    iir_push_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// Build wrapped data memory for `CascadeQ14::push`:
/// - `arrays[0]`: `%self` struct header with `sec_len` and `st_len` at their
///   structurally discovered offsets;
/// - `arrays[1]`: RO `sections` virtual `5 * cap_ro` `i16` array;
/// - `arrays[2]`: RW `state` virtual `4 * cap_rw` `i16` array;
/// - shadow words for `arrays[2]` seeded with a non-zero sentinel to verify
///   shadow restoration.
fn build_mem(
    l: &Lifted,
    info: &iir_push_ir::IirInfo,
    sections: &[BiquadQ14],
    state: &[[i16; 4]],
    (sec_len, st_len): (usize, usize),
) -> Vec<u32> {
    let w = l.memory.as_ref().expect("wrapped memory");
    assert_eq!(w.memory.arrays.len(), 3);
    let hdr = &w.memory.arrays[0];
    let sec_arr = &w.memory.arrays[1];
    let st_arr = &w.memory.arrays[2];
    assert_eq!(hdr.base, 0);
    assert!(!hdr.slice);
    assert!(sec_arr.slice && sec_arr.width == 16 && sec_arr.shadow.is_none());
    assert!(st_arr.slice && st_arr.width == 16 && st_arr.shadow.is_some());

    let unit = hdr.width / 8;
    let mut mem = vec![0u32; w.msize() as usize];
    mem[(info.sec_len_off / unit) as usize] = sec_len as u32;
    mem[(info.st_len_off / unit) as usize] = st_len as u32;

    let sb = sec_arr.base as usize;
    for (i, bq) in sections.iter().enumerate() {
        let vals = [bq.b[0], bq.b[1], bq.b[2], bq.a1, bq.a2];
        for (f, v) in vals.into_iter().enumerate() {
            mem[sb + 5 * i + f] = u32::from(v as u16);
        }
    }
    let tb = st_arr.base as usize;
    for (i, st) in state.iter().enumerate() {
        for (f, &v) in st.iter().enumerate() {
            mem[tb + 4 * i + f] = u32::from(v as u16);
        }
    }
    if let Some(sh) = st_arr.shadow {
        for k in 0..st_arr.len() as usize {
            mem[sh as usize + k] = 0x1357_2468u32.wrapping_add(k as u32);
        }
    }
    mem
}

/// Run one `CascadeQ14::push` call forward & backward on R-MIR and (when
/// `run_emu` is true) compiled PISA-T, returning `(returned_i16, updated_state)`.
fn exec_push(
    l: &Lifted,
    info: &iir_push_ir::IirInfo,
    sections: &[BiquadQ14],
    state: &[[i16; 4]],
    lens: (usize, usize),
    (x, run_emu): (i16, bool),
    label: &str,
) -> (i16, Vec<[i16; 4]>) {
    let w = l.memory.as_ref().expect("wrapped memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let vars = w.module.vars.len();
    let mem = build_mem(l, info, sections, state, lens);
    let mut start = w.store(l, &[u32::from(x as u16)]);
    start.extend_from_slice(&mem);

    let got = run(&c, Dir::Forward, FUEL, 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd interp"
    );

    let st_arr = &w.memory.arrays[2];
    let st_lo = vars + st_arr.base as usize;
    let st_hi = st_lo + st_arr.len() as usize;
    // Header, RO sections, padding, and shadow words must stay byte-exact.
    assert_eq!(&got[vars..st_lo], &start[vars..st_lo], "{label} RO prefix");
    assert_eq!(&got[st_hi..], &start[st_hi..], "{label} shadow suffix");

    if run_emu {
        let p = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
        for (from, to, dir) in [
            (&start, &got, EmuDir::Forward),
            (&got, &start, EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 20_000_000) {
                Outcome::Done(m) => assert_eq!(&m, to, "{label} emu {dir:?}"),
                o => panic!("{label} emu {dir:?}: {o:?}"),
            }
        }
    }

    let raw_ret = got[l.outputs[0]];
    assert!(
        raw_ret < 65_536,
        "{label}: i16 return word {raw_ret} < 2^16"
    );
    let mut next_state = Vec::with_capacity(state.len());
    for i in 0..state.len() {
        let mut row = [0i16; 4];
        for (f, cell) in row.iter_mut().enumerate() {
            let word = got[st_lo + 4 * i + f];
            assert!(word < 65_536, "{label}: i16 state word {word} < 2^16");
            *cell = word as u16 as i16;
        }
        next_state.push(row);
    }
    (raw_ret as u16 as i16, next_state)
}

fn sample_sections() -> [BiquadQ14; 4] {
    [
        // High-gain Q14 section (b0=1.5 hits exact +8192 tie at x=1 and both i16 clamps)
        BiquadQ14 {
            b: [24576, 8192, 4096],
            a1: -12000,
            a2: 4500,
        },
        // High-gain section that triggers positive/negative i16 saturation
        BiquadQ14 {
            b: [24000, -18000, 12000],
            a1: 10000,
            a2: -6000,
        },
        // Unity-like inverting section with odd coefficients (tests +8192 rounding)
        BiquadQ14 {
            b: [-16383, 5555, -3333],
            a1: -7777,
            a2: 2221,
        },
        // Extreme coefficient boundaries
        BiquadQ14 {
            b: [i16::MAX, i16::MIN, 16384],
            a1: -16384,
            a2: 8193,
        },
    ]
}

fn sample_inputs() -> [i16; 12] {
    [
        1,
        0,
        2,
        -1,
        1000,
        -1000,
        16384,
        -16384,
        i16::MAX,
        i16::MAX,
        i16::MIN,
        i16::MIN,
    ]
}

#[test]
fn iir_cascade_push_lifts_and_matches_native_across_dbg0_dbg2_and_caps() {
    let all_secs = sample_sections();
    let stream = sample_inputs();

    let mut dbg0_stats = Vec::new();
    for (tag, ir) in [
        ("whole dbg0", whole_dbg0()),
        ("whole dbg2", whole_dbg2()),
        ("standalone dbg0", standalone_dbg0()),
        ("standalone dbg2", standalone_dbg2()),
    ] {
        let sym = iir_push_ir::push_sym(ir);
        let info = iir_push_ir::inspect(ir, &sym);
        let ro = info.ro_spec();
        let rw = info.rw_spec();
        let is_whole_dbg0 = tag == "whole dbg0";

        for cap in [1u32, 2, 4] {
            let label = format!("{tag} cap={cap}");
            let l = recant_lift::lift_with(ir, &sym, &[(&ro, cap), (&rw, cap)])
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            let want_in = 1 + 2 + (4 * cap as usize);
            let want_out = 1 + (4 * cap as usize);
            assert_eq!(l.inputs.len(), want_in, "{label} inputs");
            assert_eq!(l.inputs[0], 16, "{label} x width");
            assert_eq!(&l.inputs[1..3], &[32, 32], "{label} len widths");
            assert!(
                l.inputs[3..].iter().all(|&w| w == 16),
                "{label} state widths"
            );
            assert_eq!(l.out_widths, vec![16u32; want_out], "{label} out_widths");
            assert_eq!(l.outputs.len(), want_out, "{label} outputs");
            assert_eq!(l.slices.len(), 2, "{label} two field slices");
            assert_eq!(l.unrolled.len(), 1, "{label} one unrolled loop");

            let w = l.memory.as_ref().expect("wrapped memory");
            let c = recant_mir::wf::check(&w.module).expect("checked");
            assert_eq!(recant_mir::park::check(&c), Ok(()), "{label}: 0 Burn");
            assert!(
                recant_ast::lower::lower(&w.program).is_ok(),
                "{label}: lowers to core.bend"
            );
            if is_whole_dbg0 {
                dbg0_stats.push((cap, l.stats.clone(), w.msize()));
            } else {
                let (_, s0, m0) = dbg0_stats
                    .iter()
                    .find(|(c0, ..)| *c0 == cap)
                    .expect("dbg0 stats");
                assert_eq!((&l.stats, w.msize()), (s0, *m0), "{label} == whole dbg0");
            }

            // Only run full PISA-T emulator on whole dbg0/dbg2 to keep Tier 1 fast.
            let run_emu = tag.starts_with("whole");
            let n = cap as usize;
            let secs = &all_secs[..n];
            let mut native = CascadeQ14::new(secs);
            let mut state = vec![[0i16; 4]; n];
            for (step, &x) in stream.iter().enumerate() {
                let want = native.push(x);
                let emu_now = run_emu && (step < 3 || step == stream.len() - 1);
                let (got, next) = exec_push(
                    &l,
                    &info,
                    secs,
                    &state,
                    (n, n),
                    (x, emu_now),
                    &format!("{label} step={step}"),
                );
                assert_eq!(got, want, "{label} step={step} x={x}");
                state = next;
            }
            // Empty cascade (len == 0) returns x unchanged and leaves state untouched.
            for &x in &[0i16, 1, -1, i16::MIN, i16::MAX] {
                let (got, next) = exec_push(
                    &l,
                    &info,
                    secs,
                    &state,
                    (0, n),
                    (x, false),
                    &format!("{label} empty x={x}"),
                );
                assert_eq!(got, x, "{label} empty x={x}");
                assert_eq!(next, state, "{label} empty state unchanged");
            }
        }
    }

    // Asymmetric capacities & mismatched runtime lengths (tests umin truncation).
    let ir = whole_dbg0();
    let sym = iir_push_ir::push_sym(ir);
    let info = iir_push_ir::inspect(ir, &sym);
    let (ro, rw) = (info.ro_spec(), info.rw_spec());
    let l_asym = recant_lift::lift_with(ir, &sym, &[(&ro, 4), (&rw, 2)]).expect("asym lift");
    let mut native1 = CascadeQ14::new(&all_secs[..1]);
    let mut state2 = vec![[0i16; 4], [111, -222, 333, -444]];
    for &x in &stream[..5] {
        let want = native1.push(x);
        let (got, next) = exec_push(
            &l_asym,
            &info,
            &all_secs[..4],
            &state2,
            (4, 1),
            (x, true),
            "asym (4, 1)",
        );
        assert_eq!(got, want, "asym (4, 1) x={x}");
        assert_eq!(next[1], [111, -222, 333, -444], "trailing state untouched");
        state2 = next;
    }
}

#[test]
fn iir_cascade_push_near_misses_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let sym = iir_push_ir::push_sym(ir);
    let info = iir_push_ir::inspect(ir, &sym);

    let misses = iir_push_near::near_misses(ir);
    assert!(
        misses.len() >= 35,
        "expected >= 35 near misses, got {}",
        misses.len()
    );
    for nm in &misses {
        let opts: Vec<(&str, u32)> = nm.opts.iter().map(|(k, c)| (k.as_str(), *c)).collect();
        match recant_lift::lift_with(&nm.ir, &sym, &opts) {
            Ok(_) => panic!("lifter unexpectedly accepted near miss `{}`", nm.what),
            Err(e) => {
                let s = e.to_string();
                assert!(
                    s.contains(nm.lifter),
                    "near miss `{}`: want `{}`, got `{s}`",
                    nm.what,
                    nm.lifter
                );
            }
        }
    }

    let (ro, rw) = (info.ro_spec(), info.rw_spec());
    let secs = &sample_sections()[..2];
    let stream = sample_inputs();
    let mut native_ref = CascadeQ14::new(secs);
    let expected: Vec<i16> = stream.iter().map(|&x| native_ref.push(x)).collect();

    let mutants = iir_push_ir::mutants(ir);
    assert_eq!(mutants.len(), 8);
    for m in &mutants {
        let l = recant_lift::lift_with(&m.ir, &sym, &[(&ro, 2), (&rw, 2)])
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        let mut state = vec![[0i16; 4]; 2];
        let mut got_stream = Vec::with_capacity(stream.len());
        for &x in &stream {
            let (y, next) = exec_push(&l, &info, secs, &state, (2, 2), (x, false), m.what);
            got_stream.push(y);
            state = next;
        }
        assert_ne!(
            got_stream, expected,
            "semantic mutant `{}` unexpectedly matched native output",
            m.what
        );
    }
}
