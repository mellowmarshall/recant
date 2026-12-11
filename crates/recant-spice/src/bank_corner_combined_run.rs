//! Issue #1826 (Refs #586) Part 2: Live `ngspice 45.2` `6,144`-cycle
//! `Antipodal` + `SCHED_060_DERATED` + `LOOP_SIG05_PELGROM` runner with
//! optional `1×` even ripple and Part 1 measured BSIM-CMG [`FrontEndPerturb`].

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank::{Cx, Design};
use crate::bank_anchor::{FROZEN_EVEN_BUDGET, PRIMARY_JOINT_SHARE, share_stats};
use crate::bank_corner_combined::{
    LiveCombinedCase, LiveCombinedResult, analyze_relock_span, live_combined_matrix,
};
use crate::bank_corner_derated_tune::{
    DeratedCornerSpec, LOOP_SIG05_PELGROM, SCHED_060_DERATED, derated_corner_specs,
};
use crate::bank_corner_even_policy::ripple_track_max_err;
use crate::bank_corner_hot::design_at;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RELOCK_CYCLES, TAIL_CYCLES, design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_th::{CH_STAR_IDX, FrontEndPerturb, ThDeckResult};
use crate::bank_corner_th_sweep::{sample_cycle_antipodal_frontend, strobe_ramp_weights};
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device};
use crate::bank_relock::{Law, tail};
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{Acc, DC_COMP_AREA, Slow, State, StrobeTable};
use crate::bank_slow_run::{Case, Looped, Plant};
use crate::bank_slow_segment::{SEGMENT, segment_with_even, stored_card};
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// Live `ngspice 45.2` slow-loop runner under `StrobeMode::Antipodal` with
/// optional steady even-harmonic ripple AND measured BSIM-CMG [`FrontEndPerturb`].
#[allow(clippy::too_many_arguments)]
pub fn run_held_with_even_frontend(
    (d_ctrl, tau_ctrl): (&Design, f64),
    p: &Plant,
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
    even: Option<[Cx; 3]>,
    fe: FrontEndPerturb,
    dir: &Path,
) -> Result<Looped, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !s.m.is_multiple_of(SEGMENT) || !cycles.is_multiple_of(s.m) {
        return Err(format!("{cycles} cycles, M {}, segments {SEGMENT}", s.m));
    }
    let tab = StrobeTable::new(d_ctrl);
    let ramp_w = strobe_ramp_weights(d_ctrl);
    let (start, deltas) = (
        law.start(d_ctrl, tau_ctrl, c),
        law.steps(s, d_ctrl, tau_ctrl, c),
    );
    let mut st = State::new(&start);
    let mut drive = start.clone();
    let mut drives = vec![start];
    let mut acc = Acc {
        dc: 0,
        k: vec![[0, 0]; tab.n_harm],
    };
    let mut sched = Stepper::new(*hold);
    let mut state: Option<Vec<(String, f64)>> = None;
    let mut all = Vec::new();
    let card = stored_card(p)?;
    for first in (0..cycles).step_by(SEGMENT) {
        let (got, end) =
            segment_with_even(p, c, &drive, (first, state.as_deref()), (&card, dir), even)?;
        for (i, y) in got.iter().enumerate() {
            let n = first + i;
            sample_cycle_antipodal_frontend(
                s,
                &tab,
                d_ctrl.pick.vdd,
                Some(&ramp_w),
                fe,
                DC_COMP_AREA,
                &mut acc,
                (seed, n),
                &y.strobed,
            );
            if (n + 1) % s.m == 0 {
                drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &deltas));
                drives.push(drive.clone());
                acc.dc = 0;
                acc.k.fill([0, 0]);
            }
        }
        all.extend(got);
        state = Some(end);
    }
    Ok(Looped {
        cycles: all,
        drives,
        held: sched.held,
    })
}

/// Run or replay all `6` live Part 2 `6,144`-cycle `ngspice 45.2` runs.
pub fn run_live_combined_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    decks: &[ThDeckResult; 10],
    workers: usize,
) -> Result<[LiveCombinedResult; 6], String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    for d in [&cosim, &slow_dir] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let specs = live_combined_matrix();
    let der = derated_corner_specs();
    let mut benches = Vec::with_capacity(specs.len());
    for sp in &specs {
        benches.push(vf::bench(
            &tools,
            &mut cache,
            Flavor::Sram,
            der[sp.derated_idx].cond,
        )?);
    }
    let (tau_tt, t0, next) = (taus[1][0].tau_s, Instant::now(), AtomicUsize::new(0));
    type LiveOut = Result<(LiveCombinedResult, f64), String>;
    let out: Mutex<Vec<Option<LiveOut>>> = Mutex::new((0..specs.len()).map(|_| None).collect());

    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&sp) = specs.get(i) else { break };
                    let (tr0, ds, b) = (Instant::now(), der[sp.derated_idx], &benches[i]);
                    let tau_plant = ds.tau_ps * 1e-12;
                    let d_plant = if (ds.vdd - px::PICKS[1].vdd).abs() < 1e-9 {
                        design_for_tau(1, tau_tt)
                    } else {
                        design_at(sp.label, px::PICKS[1].hz, ds.vdd, tau_tt)
                    };
                    let timing = bc::timing(&px::Pick {
                        vdd: ds.vdd,
                        ..px::PICKS[1]
                    });
                    let l = turned_law(sp.ff_err);
                    let sd = unseen_seed(&sp.case, &LOOP, &l, sp.seed_idx);
                    let (even, fe) = match sp.th_deck_idx {
                        Some(di) => (
                            Some(decks[di].spec.even),
                            decks[di].caps[CH_STAR_IDX].perturb,
                        ),
                        None => (None, FrontEndPerturb::ZERO),
                    };
                    let plant = Plant {
                        tools: b.tools(),
                        temp: ds.cond.temp,
                        design: &d_plant,
                        timing: &timing,
                        ph: bc::PHASE,
                        tau: tau_plant,
                    };
                    let cfg = (&LOOP_SIG05_PELGROM, &l, &SCHED_060_DERATED);
                    let res = run_held_with_even_frontend(
                        (&d_plant, tau_plant),
                        &plant,
                        &sp.case,
                        cfg,
                        (RELOCK_CYCLES, sd),
                        even,
                        fe,
                        &slow_dir,
                    )
                    .map(|lo| {
                        (
                            eval_live_combined(sp, &d_plant, ds, even, lo),
                            tr0.elapsed().as_secs_f64(),
                        )
                    });
                    out.lock().unwrap()[i] = Some(res);
                }
            }));
        }
    });
    let tot = t0.elapsed().as_secs_f64();
    let pairs: Vec<(LiveCombinedResult, f64)> = out
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect::<Result<_, _>>()?;
    let mut results = Vec::with_capacity(6);
    for (i, (r, dt)) in pairs.into_iter().enumerate() {
        let (tt, c, s) = (r.tt, r.cor, r.cor_span);
        eprintln!(
            "  P2-LIVE [{:02}/6 {dt:.1}s {tot:.1}s] {:<25} | trk={:.4e} | held={:?} | TT=({:4}/1024 l={:4} ms={:.4} b1={}) | COR=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={}) | span(fl={:?} pre={} post={} cont={} last={:?} h={:?}) | k3={:.4}%/{:.4}% by_h={:?}",
            i + 1,
            r.spec.label,
            r.tail_track_err_max,
            r.held,
            tt.0,
            tt.1,
            tt.3,
            tt.4,
            c.0,
            c.1,
            c.2,
            c.3,
            c.4,
            s.first_lock,
            s.pre_held_out,
            s.post_held_out,
            s.max_cont_out,
            s.last_out_cycle,
            s.out_by_harm,
            r.k3_amp_rms_pct,
            r.k3_amp_max_pct,
            r.tail_by_harm,
        );
        results.push(r);
    }
    Ok(results.try_into().unwrap())
}

fn eval_live_combined(
    sp: LiveCombinedCase,
    d_plant: &Design,
    ds: DeratedCornerSpec,
    even: Option<[Cx; 3]>,
    lo: Looped,
) -> LiveCombinedResult {
    let m = LOOP_SIG05_PELGROM.m;
    let cdev = Device {
        flavor: Flavor::Sram,
        vdd: ds.vdd,
        set: ds.set,
        joint: PRIMARY_JOINT_SHARE,
        worst: 0.0,
        even: FROZEN_EVEN_BUDGET[1],
    };
    let judge = |dev: &Device| {
        let t = tail(d_plant, &lo.cycles, m, dev);
        let ss = share_stats(d_plant, &lo.cycles, dev, TAIL_CYCLES);
        (
            t.within,
            t.longest,
            t.lock.is_some_and(|x| x.1 == 0),
            ss.max_share,
            ss.band_1st_fails,
        )
    };
    let t_cor = tail(d_plant, &lo.cycles, m, &cdev);
    let cor_span = analyze_relock_span(d_plant, &lo.cycles, m, &cdev, lo.held);
    let end = &lo.cycles[lo.cycles.len().saturating_sub(TAIL_CYCLES)..];
    let tail_trk = even.map_or(0.0, |ev| {
        ripple_track_max_err(end, ev)
            .into_iter()
            .fold(0.0f64, f64::max)
    });
    let (sq, mx) = end.iter().fold((0.0, 0.0f64), |(sq, mx), y| {
        let a3 = bc::errors(d_plant, &y.v)[1].1.abs();
        (sq + a3 * a3, mx.max(a3))
    });
    LiveCombinedResult {
        spec: sp,
        held: lo.held,
        tail_track_err_max: tail_trk,
        tt: judge(&ms::SRAM_060),
        cor: judge(&cdev),
        cor_span,
        k3_amp_rms_pct: 100.0 * (sq / end.len().max(1) as f64).sqrt(),
        k3_amp_max_pct: 100.0 * mx,
        tail_by_harm: t_cor.by_harmonic,
    }
}
