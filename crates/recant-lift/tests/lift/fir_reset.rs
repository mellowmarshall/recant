use crate::{fir_reset_ir, fir_reset_near};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::fir::Fir;

fn whole_dbg0() -> &'static str {
    fir_reset_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    fir_reset_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg0() -> &'static str {
    fir_reset_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn standalone_dbg2() -> &'static str {
    fir_reset_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn build_mem(
    l: &Lifted,
    info: &fir_reset_ir::FirInfo,
    history: &[i16],
    active_len: usize,
) -> Vec<u32> {
    let w = l.memory.as_ref().expect("wrapped memory");
    assert_eq!(w.memory.arrays.len(), 2);
    let hdr = &w.memory.arrays[0];
    let hist_arr = &w.memory.arrays[1];
    assert_eq!(hdr.base, 0);
    assert!(!hdr.slice);
    assert!(hist_arr.slice && hist_arr.width == 16 && hist_arr.shadow.is_some());

    let unit = hdr.width / 8;
    let mut mem = vec![0u32; w.msize() as usize];
    for (word, slot) in mem.iter_mut().enumerate().take(hdr.len() as usize) {
        *slot = 0xA500_0001u32.wrapping_add((word as u32) * 0x1111);
    }
    mem[(info.hist_len_off / unit) as usize] = active_len as u32;

    let hb = hist_arr.base as usize;
    let slots = hist_arr.slot_len().expect("slot_len") as usize;
    for k in 0..slots {
        mem[hb + k] = 0x0000_BEEFu32.wrapping_sub(k as u32);
    }
    for (i, &v) in history.iter().enumerate() {
        mem[hb + i] = u32::from(v as u16);
    }
    if let Some(sh) = hist_arr.shadow {
        for k in 0..hist_arr.len() as usize {
            mem[sh as usize + k] = 0x1357_2468u32.wrapping_add(k as u32);
        }
    }
    mem
}

fn exec_reset(
    l: &Lifted,
    info: &fir_reset_ir::FirInfo,
    history: &[i16],
    active_len: usize,
    run_emu: bool,
    label: &str,
) -> Vec<i16> {
    let w = l.memory.as_ref().expect("wrapped memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let vars = w.module.vars.len();
    let mem = build_mem(l, info, history, active_len);
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);

    let got = run(&c, Dir::Forward, FUEL, 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd interp"
    );

    let hist_arr = &w.memory.arrays[1];
    let hb = hist_arr.base as usize;
    let cap = hist_arr.len() as usize;
    let h_lo = vars + hb;
    let h_hi = h_lo + cap;

    assert_eq!(
        &got[vars..h_lo],
        &start[vars..h_lo],
        "{label} taps/header RO"
    );
    assert_eq!(&got[h_hi..], &start[h_hi..], "{label} pad/shadow RO");

    assert_eq!(got[w.inputs[0]], active_len as u32, "{label} len var");
    for (k, &orig) in history.iter().enumerate() {
        assert_eq!(
            got[w.inputs[1 + k]],
            u32::from(orig as u16),
            "{label} original input history[{k}] preserved for reversal"
        );
    }
    for &out_var in &w.outputs {
        assert_eq!(got[out_var], 0, "{label} save output cleared");
    }
    for (anc, &val) in got
        .iter()
        .enumerate()
        .take(vars)
        .skip(w.inputs.len() + w.outputs.len())
    {
        assert_eq!(val, 0, "{label} ancilla {anc} clean");
    }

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

    let mut next_hist = Vec::with_capacity(cap);
    for k in 0..cap {
        let word = got[h_lo + k];
        assert!(word < 65_536, "{label}: i16 word {word} < 2^16");
        next_hist.push(word as u16 as i16);
    }
    next_hist
}

fn native_nonzero_history(taps: &[i16], drive: &[i16], cap: usize) -> Vec<i16> {
    let mut fir = Fir::new(taps);
    let mut recent = vec![0i16; taps.len()];
    for &x in drive {
        let _ = fir.push(x);
        recent.rotate_right(1);
        recent[0] = x;
    }
    let mut fresh = Fir::new(taps);
    let probe = [1234i16, -2345, 7777, -32768, 32767];
    let dirty_y: Vec<i16> = {
        let mut dirty = fir.clone();
        probe.iter().map(|&x| dirty.push(x)).collect()
    };
    fir.reset();
    let reset_y: Vec<i16> = probe.iter().map(|&x| fir.push(x)).collect();
    let fresh_y: Vec<i16> = probe.iter().map(|&x| fresh.push(x)).collect();
    assert_eq!(reset_y, fresh_y, "native Fir::reset matches fresh Fir::new");
    assert!(
        recent.iter().all(|&v| v != 0),
        "driven native history elements are nonzero before reset"
    );
    if taps.len() >= 2 {
        assert_ne!(
            dirty_y, fresh_y,
            "native nonzero FIR history differs from rest before reset"
        );
    }
    let mut full = recent;
    for extra in full.len()..cap {
        full.push(19001i16.wrapping_add((extra as i16).wrapping_mul(173)));
    }
    full
}

#[test]
fn fir_reset_lifts_and_matches_native_across_dbg0_dbg2_and_caps() {
    let taps_all: [i16; 4] = [16384, -12000, 8192, -4096];
    let drive: [i16; 6] = [12000, -15000, 32767, -32768, 5555, -7777];

    let mut dbg0_stats = Vec::new();
    for (tag, ir) in [
        ("whole dbg0", whole_dbg0()),
        ("whole dbg2", whole_dbg2()),
        ("standalone dbg0", standalone_dbg0()),
        ("standalone dbg2", standalone_dbg2()),
    ] {
        let sym = fir_reset_ir::reset_sym(ir);
        let info = fir_reset_ir::inspect(ir, &sym);
        let rw = info.rw_spec();
        let is_whole_dbg0 = tag == "whole dbg0";

        for cap in [1u32, 2, 3, 4] {
            let label = format!("{tag} cap={cap}");
            let l = recant_lift::lift_with(ir, &sym, &[(&rw, cap)])
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            let n = cap as usize;
            assert_eq!(l.inputs.len(), 1 + n, "{label} inputs");
            assert_eq!(l.inputs[0], 32, "{label} len width");
            assert!(
                l.inputs[1..].iter().all(|&w| w == 16),
                "{label} hist widths"
            );
            assert_eq!(l.out_widths, vec![16u32; n], "{label} out_widths");
            assert_eq!(l.outputs.len(), n, "{label} outputs");
            assert_eq!(l.slices.len(), 1, "{label} one field slice");
            assert!(l.unrolled.is_empty(), "{label} acyclic clear");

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

            let run_emu = tag.starts_with("whole");
            for active_len in 0..=n {
                let hist = if active_len == 0 {
                    (0..n)
                        .map(|k| (-10001i16).wrapping_add((k as i16).wrapping_mul(3137)))
                        .collect()
                } else {
                    native_nonzero_history(&taps_all[..active_len], &drive, n)
                };
                let got = exec_reset(
                    &l,
                    &info,
                    &hist,
                    active_len,
                    run_emu,
                    &format!("{label} len={active_len}"),
                );
                let mut want = hist.clone();
                want[..active_len].fill(0);
                assert_eq!(got, want, "{label} len={active_len}");
            }
        }
    }

    let ir = whole_dbg0();
    let eq_ir = fir_reset_ir::guarded_empty_equiv(ir);
    let sym = fir_reset_ir::reset_sym(&eq_ir);
    let info = fir_reset_ir::inspect(&eq_ir, &sym);
    let rw = info.rw_spec();
    let l_eq = recant_lift::lift_with(&eq_ir, &sym, &[(&rw, 4)]).expect("guarded empty lifts");
    for active_len in 0..=4usize {
        let hist = if active_len == 0 {
            vec![11, -22, 33, -44]
        } else {
            native_nonzero_history(&taps_all[..active_len], &drive, 4)
        };
        let got = exec_reset(&l_eq, &info, &hist, active_len, true, "guarded empty");
        let mut want = hist;
        want[..active_len].fill(0);
        assert_eq!(got, want, "guarded empty len={active_len}");
    }
}

#[test]
fn fir_reset_near_misses_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let sym = fir_reset_ir::reset_sym(ir);
    let info = fir_reset_ir::inspect(ir, &sym);

    let misses = fir_reset_near::near_misses(ir);
    assert!(
        misses.len() >= 50,
        "expected >= 50 near misses, got {}",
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

    let hist = vec![12000i16, -15000, 32767, -32768];
    let mutants = fir_reset_ir::mutants(ir);
    assert_eq!(mutants.len(), 5);
    for m in &mutants {
        let spec = m.spec_override.clone().unwrap_or_else(|| info.rw_spec());
        let l = recant_lift::lift_with(&m.ir, &sym, &[(&spec, 4)])
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        let mut minfo = info.clone();
        if m.spec_override.is_some() {
            minfo.hist_len_off = info.hist_ptr_off - 4;
        }
        let mut disagreed = false;
        for active_len in [1usize, 2, 4] {
            let got = if m.spec_override.is_some() {
                let w = l.memory.as_ref().expect("wrapped memory");
                let c = recant_mir::wf::check(&w.module).expect("checked");
                let vars = w.module.vars.len();
                let mut mem = build_mem(&l, &info, &hist, active_len);
                let unit = w.memory.arrays[0].width / 8;
                mem[(minfo.hist_len_off / unit) as usize] = 4;
                let mut start = w.store(&l, &[]);
                start.extend_from_slice(&mem);
                let out = run(&c, Dir::Forward, FUEL, 64, &start).expect("fwd");
                let hb = vars + w.memory.arrays[1].base as usize;
                (0..4)
                    .map(|k| out[hb + k] as u16 as i16)
                    .collect::<Vec<_>>()
            } else {
                exec_reset(&l, &minfo, &hist, active_len, false, m.what)
            };
            let mut want = hist.clone();
            want[..active_len].fill(0);
            if got != want {
                disagreed = true;
                break;
            }
        }
        assert!(
            disagreed,
            "semantic mutant `{}` unexpectedly matched native output",
            m.what
        );
    }
}
