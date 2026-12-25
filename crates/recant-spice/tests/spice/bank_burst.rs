//! The #18 reference bank in a burst (issue #1068; src/bank_burst.rs): its
//! cold ring-up, its coast-down and its active drain in ngspice 45.2,
//! against the exact steps of `bank_sim` and `apps_tank`'s 5-τ bound, and
//! three mutants (half Q, no sustainer, no data load). Run the live tests
//! with `cargo test --release -p recant-spice --test spice bank_burst --
//! --ignored --nocapture`.

#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_burst::STEPS,
    bank_burst_summary::{BurstSummary, Ringup, Steady, Stop},
    bank_burst_trace::{CycleStat, Totals, measure},
    ngspice,
};
use recant_spice::{
    bank_burst::{Bench, Bound, Deck, Run, STARTUP_TAUS, vectors},
    bank_burst_summary::{level_993, targets},
    bank_burst_trace::{crossing, settle},
    bank_lock::{SUSTAINER, Sustainer},
    bank_sim::{Cycle, Plan, run_from, start},
};
#[cfg(feature = "opt-in")]
use std::f64::consts::PI;

/// The steady window: cycles, and the last ones averaged.
#[cfg(feature = "opt-in")]
const STEADY: (usize, usize) = (20, 10);
/// The step-halving check's cycles.
#[cfg(feature = "opt-in")]
const HALVING: usize = 300;
/// The mutants' common window, cycles.
#[cfg(feature = "opt-in")]
const WINDOW: usize = 1200;
/// `bank_sim`'s steps per cycle on the live comparison.
#[cfg(feature = "opt-in")]
const SIM_STEPS: usize = 160;

/// The steady window's run: short, so at 4 × [`STEPS`] (the trapezoid's
/// frequency warping, `(kωh)²/12`, detunes the 9th harmonic by a fraction
/// of its bandwidth at [`STEPS`]).
#[cfg(feature = "opt-in")]
fn steady_run() -> Run {
    Run {
        steps: 4 * STEPS,
        ..Run::of(STEADY.0)
    }
}

fn reference() -> Bench {
    Bench::reference().expect("the data stage")
}

/// `bank_sim` from `x0`, the sustainer's feed-forward alone (gain 0) on
/// or off, over `cycles` at `steps`.
fn sim(b: &Bench, x0: Vec<f64>, drive: bool, cycles: usize, steps: usize) -> Vec<Cycle> {
    let sus = Sustainer {
        gain: 0.0,
        ..SUSTAINER
    };
    let loads = vec![(b.load.c, 0.0); cycles];
    run_from(
        &Plan {
            design: &b.d,
            tau: b.load.tau,
            cycles: &loads,
            sustainer: &sus,
            steps,
            drift_ppm: 0.0,
        },
        x0,
        drive,
    )
}

/// `bank_sim`'s fundamental over the target's, per cycle.
fn sim_fund(b: &Bench, r: &[Cycle]) -> Vec<f64> {
    let t = b.d.target(1).abs();
    r.iter().map(|c| c.v[0].abs() / t).collect()
}

fn rel(a: f64, b: f64) -> f64 {
    a / b - 1.0
}

#[test]
fn decks_start_cold_or_steady() {
    let b = reference();
    let cold = Deck::Ringup(1.0).text(&b, Run::of(10));
    let ics: Vec<&str> = cold.lines().filter(|l| l.contains("IC=")).collect();
    assert_eq!(ics.len(), 2 + 2 * b.d.res.len());
    assert!(ics.iter().all(|l| l.ends_with("IC=0e0")), "{ics:?}");
    assert!(cold.contains(" uic\n") && cold.contains("VSUS sus n 0"));
    let x = start(&b.d);
    let stop = Deck::Stop(Some(100.0)).text(&b, Run::of(10));
    assert!(stop.contains(&format!("CS n 0 {:e} IC={:e}", b.d.c0(), x[0])));
    assert!(stop.contains(&format!("CL l 0 {:e} IC={:e}", b.load.c, x[x.len() - 2])));
    assert!(stop.contains("RD n 0 1e2") && stop.contains("v(ed) v(el)"));
    let sources: Vec<&str> = stop.lines().filter(|l| l.starts_with('I')).collect();
    assert_eq!(sources.len(), b.d.res.len());
    assert!(sources.iter().all(|l| l.contains("SIN(0 0e0 ")));
    let steady = Deck::Steady.text(&b, Run::of(10));
    assert!(!steady.contains("RD ") && !steady.contains("SIN(0 0e0 "));
    let none = b.zero_load();
    let d = Deck::Ringup(0.0).text(&none, Run::of(10));
    assert!(!d.contains("RL ") && !d.contains("CL ") && d.contains("SIN(0 0e0 "));
    assert_eq!(vectors(&none).len(), vectors(&b).len() - 2);
    let half = b.half_q();
    for (h, r) in half.d.res.iter().zip(&b.d.res) {
        assert_eq!((h.rm, h.lm, h.cm), (2.0 * r.rm, r.lm, r.cm));
    }
}

#[test]
fn the_bound_is_apps_tanks_five_tau() {
    assert_eq!(STARTUP_TAUS, 5.0);
    assert!((level_993() - 0.993262).abs() < 1e-6);
    let b = reference();
    let bd = Bound::of(&b.d);
    let steady = b.d.steady();
    let tau = steady.iter().map(|h| b.d.tau_cycles(h)).fold(0.0, f64::max);
    assert_eq!(bd.tau, tau);
    assert_eq!(bd.stored, steady.iter().map(|h| h.stored).sum::<f64>());
    assert_eq!(bd.loss_per_cycle, b.d.loss_per_cycle());
    assert_eq!(bd.burst, bd.stored + 5.0 * tau * bd.loss_per_cycle);
    assert_eq!(bd.breakeven, bd.burst / bd.loss_per_cycle);
    assert_eq!(b.d.tau_cycles(&steady[0]), tau);
    assert!(tau > 1000.0 && tau < 1100.0, "{tau}");
    let half = Bound::of(&b.half_q().d);
    let ratio = half.loss_per_cycle / bd.loss_per_cycle;
    assert!(ratio > 1.999 && ratio < 2.0, "{ratio}");
    assert!(half.tau / tau > 0.5 && half.tau / tau < 0.6, "{}", half.tau);
    let (_, rms) = targets(&b);
    let drop = bd.stored - Bound::of(&b.zero_load().d).stored;
    assert!(
        rel(drop, 0.5 * b.load.c * rms * rms).abs() < 1e-12,
        "{drop:e}"
    );
}

#[test]
fn bank_sim_cold_ringup_and_coast_conserve() {
    let b = reference();
    let (cycles, steps) = (300, 40);
    let tau = Bound::of(&b.d).tau;
    let x0 = vec![0.0; start(&b.d).len()];
    let up = sim(&b, x0, true, cycles, steps);
    let sum = |r: &[Cycle], f: fn(&Cycle) -> f64| r.iter().map(f).sum::<f64>();
    let lost = sum(&up, |c| c.res) + sum(&up, |c| c.cell);
    let end = up[cycles - 1].stored;
    assert!((sum(&up, |c| c.sustained) - lost - end).abs() < 1e-6 * end);
    let f = sim_fund(&b, &up);
    for c in [50, 100, cycles - 1] {
        let want = 1.0 - (-(c as f64 + 0.5) / tau).exp();
        assert!(rel(f[c], want).abs() < 0.01, "{c}: {} {want}", f[c]);
    }
    let n20 = (tau * 1.25f64.ln() + 0.5).ceil() as usize;
    assert!(
        settle(&f, 0.2).is_some_and(|n| n.abs_diff(n20) <= 2),
        "{n20}"
    );
    assert_eq!(settle(&f, 0.5), None);
    let x = start(&b.d);
    let down = sim(&b, x, false, cycles, steps);
    let w0 = recant_spice::bank_sim::stored_at_start(&b.d, 0.0);
    let lost = sum(&down, |c| c.res) + sum(&down, |c| c.cell);
    assert!(sum(&down, |c| c.sustained) == 0.0);
    assert!((w0 - lost - down[cycles - 1].stored).abs() < 1e-6 * w0);
    let f = sim_fund(&b, &down);
    let t = crossing(&f, (-0.25f64).exp()).expect("a quarter τ");
    assert!(rel(t, 0.25 * tau).abs() < 0.02, "{t} {tau}");
}

/// The table row of a stop.
#[cfg(feature = "opt-in")]
fn stop_row(name: &str, s: &Stop, dc: f64) {
    let t = &s.totals;
    println!(
        "| {name} | {} | {} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.2e} |",
        s.tau.map_or("–".into(), |x| format!("{x:.1}")),
        s.n5.map_or("–".into(), |x| x.to_string()),
        s.n1.map_or("–".into(), |x| x.to_string()),
        (t.stored0 - dc) * 1e12,
        t.motional * 1e12,
        t.load * 1e12,
        t.drain * 1e12,
        t.residual() / t.stored0
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn burst_ringup_against_bank_sim_and_the_bound() {
    let b = reference();
    let bd = Bound::of(&b.d);
    let cycles = (5.6 * bd.tau).ceil() as usize;
    let st = measure(&b, Deck::Steady, steady_run()).expect("steady");
    let sc = st.cycles(&b);
    let s = Steady::of(&b, &sc, STEADY.1);
    let ts = Totals::of(&sc, st.stored(&b, 0), sc.len());
    let tr = measure(&b, Deck::Ringup(1.0), Run::of(cycles)).expect("ring-up");
    let c = tr.cycles(&b);
    let r = Ringup::of(&b, &c);
    let t = Totals::of(&c, 0.0, cycles);
    let sum = BurstSummary::of(&b, &c, s).expect("settled to 99.3 %");
    let half = Run {
        steps: 2 * STEPS,
        ..Run::of(HALVING)
    };
    let fine = measure(&b, Deck::Ringup(1.0), half).expect("halved");
    let fc = fine.cycles(&b);
    let (ta, tb) = (Totals::of(&c, 0.0, HALVING), Totals::of(&fc, 0.0, HALVING));
    let ff = Ringup::of(&b, &fc).fund[HALVING - 1];
    let x0 = vec![0.0; start(&b.d).len()];
    let ex = sim(&b, x0, true, cycles, SIM_STEPS);
    let ef = sim_fund(&b, &ex);
    let en = [0.95, 0.99, level_993()].map(|x| settle(&ef, x));
    let e_del: f64 = ex.iter().map(|c| c.sustained).sum();
    let e_mot: f64 = ex.iter().map(|c| c.res).sum();
    let e_end = ex[cycles - 1].stored;
    println!(
        "reference bank: τ {:.1} cycles, 5τ {:.1}; run {cycles} cycles at {STEPS} steps",
        bd.tau, bd.startup
    );
    println!(
        "steady: stored {:.4} pJ (design {:.4}), motional {:.5} fJ/cycle (design {:.5}), load {:.5} fJ/cycle, delivered {:.5} fJ/cycle, residual {:.1e}",
        s.stored_ac * 1e12,
        bd.stored * 1e12,
        s.motional * 1e15,
        bd.loss_per_cycle * 1e15,
        s.load * 1e15,
        s.delivered * 1e15,
        ts.residual() / ts.delivered
    );
    println!(
        "| | N_95 | N_99 | N_99.3 | RMS N_99.3 | E_delivered (pJ) | E_motional (pJ) | E_load (pJ) | E_stored (pJ) | residual |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    let n = |x: Option<usize>| x.map_or("–".into(), |x| x.to_string());
    println!(
        "| ngspice | {} | {} | {} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.1e} |",
        n(r.n[0]),
        n(r.n[1]),
        n(r.n[2]),
        n(r.rms_n993),
        t.delivered * 1e12,
        t.motional * 1e12,
        t.load * 1e12,
        t.stored * 1e12,
        t.residual() / t.delivered
    );
    println!(
        "| bank_sim | {} | {} | {} | – | {:.3} | {:.3} | – | {:.3} | – |",
        n(en[0]),
        n(en[1]),
        n(en[2]),
        e_del * 1e12,
        e_mot * 1e12,
        e_end * 1e12
    );
    println!(
        "| 1 − e^(−N/τ) | {:.0} | {:.0} | {:.0} | – | – | – | – | – | – |",
        bd.tau * 20f64.ln(),
        bd.tau * 100f64.ln(),
        bd.tau * STARTUP_TAUS
    );
    println!(
        "step halving over {HALVING} cycles: delivered {:+.4}%, motional {:+.4}%, fundamental {:.6} vs {:.6}",
        100.0 * rel(ta.delivered, tb.delivered),
        100.0 * rel(ta.motional, tb.motional),
        r.fund[HALVING - 1],
        ff
    );
    println!(
        "| Ring-up to | cycles | E_ringup (pJ) | bank scope (pJ) | 5-τ bound (pJ) | ratio | N_be bank | N_be all | 5-τ N_be | f_be (kHz) | 5-τ f_be (kHz) |\n|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for (name, a) in ["99 %", "99.3 %"].iter().zip(&sum.at) {
        println!(
            "| {name} | {} | {:.3} | {:.3} | {:.3} | {:.4} | {:.0} | {:.0} | {:.0} | {:.3} | {:.3} |",
            a.cycles,
            a.ringup * 1e12,
            a.bank * 1e12,
            bd.burst * 1e12,
            a.bank / bd.burst,
            a.idle,
            a.idle_all,
            bd.breakeven,
            a.rate * 1e-3,
            b.d.pick.f / bd.breakeven * 1e-3
        );
    }
    assert!(rel(s.stored_ac, bd.stored).abs() < 1e-3);
    assert!(rel(s.motional, bd.loss_per_cycle).abs() < 1e-3);
    assert!(ts.residual().abs() < 1e-3 * ts.delivered);
    assert!(t.residual().abs() < 1e-3 * t.delivered, "{t:?}");
    let n993 = r.n[2].expect("99.3 %");
    assert!((n993 as f64 / bd.startup - 1.0).abs() < 0.02, "{n993}");
    for (a, e) in r.n.iter().zip(&en) {
        assert!(
            a.zip(*e).is_some_and(|(a, e)| a.abs_diff(e) <= 2),
            "{a:?} {e:?}"
        );
    }
    assert!(rel(t.delivered, e_del).abs() < 0.005 && rel(t.stored, e_end).abs() < 0.005);
    assert!(rel(t.motional, e_mot).abs() < 0.005);
    assert!(rel(ta.delivered, tb.delivered).abs() < 0.005);
    assert!((r.fund[HALVING - 1] - ff).abs() < 1e-4);
    for a in &sum.at {
        assert!(a.bank < bd.burst && a.idle < bd.breakeven && a.bank > 0.5 * bd.burst);
    }
    ngspice::assert_budget_kept();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn burst_stop_coast_and_drain() {
    let b = reference();
    let bd = Bound::of(&b.d);
    let dc = b.dc_stored();
    let cycles = (5.2 * bd.tau).ceil() as usize;
    let tr = measure(&b, Deck::Stop(None), Run::of(cycles)).expect("coast");
    let coast = Stop::of(&b, &tr.cycles(&b), tr.stored(&b, 0));
    let w = 2.0 * PI * b.d.pick.f;
    let matched = 1.0 / (w * (b.d.c0() + b.load.c));
    let drains: Vec<(f64, Stop)> = [10.0, 100.0, matched]
        .into_iter()
        .map(|rd| {
            let run = Run {
                samples: 128,
                ..Run::of(150)
            };
            let t = measure(&b, Deck::Stop(Some(rd)), run).expect("drain");
            (rd, Stop::of(&b, &t.cycles(&b), t.stored(&b, 0)))
        })
        .collect();
    println!(
        "design: τ {:.1} cycles, stored {:.3} pJ (time average above the DC), DC {:.3} pJ",
        bd.tau,
        bd.stored * 1e12,
        dc * 1e12
    );
    println!(
        "| Stop | τ to 1/e (cycles) | N_5% | N_1% | E_stored AC at 0 (pJ) | E_motional (pJ) | E_load (pJ) | E_drain (pJ) | residual |\n|---|---|---|---|---|---|---|---|---|"
    );
    stop_row("coast", &coast, dc);
    for (rd, s) in &drains {
        stop_row(&format!("drain {rd:.0} Ω"), s, dc);
    }
    let t = &coast.totals;
    let tau = coast.tau.expect("1/e");
    assert!(rel(tau, bd.tau).abs() < 0.03, "{tau}");
    assert!(t.residual().abs() < 1e-3 * t.stored0, "{t:?}");
    assert!(rel(t.dissipated(), t.stored0 - dc).abs() < 0.01);
    assert!(rel(t.stored0 - dc, bd.stored).abs() < 0.05);
    let n1 = coast.n1.expect("1 %");
    assert!(n1 > (4.0 * bd.tau) as usize && n1 < cycles);
    for (rd, s) in &drains {
        let t = &s.totals;
        assert!(s.n1.is_some_and(|n| n * 10 < n1), "{rd}: {s:?}");
        assert!(t.residual().abs() < 0.01 * t.stored0, "{rd}: {t:?}");
        assert!(t.drain > 0.5 * t.stored0, "{rd}: {t:?}");
    }
    ngspice::assert_budget_kept();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn burst_mutants() {
    let b = reference();
    let half = b.half_q();
    let none = b.zero_load();
    let lost = |c: &[CycleStat]| c.iter().map(|c| c.motional + c.load).sum::<f64>();
    let ring = |x: &Bench| measure(x, Deck::Ringup(1.0), Run::of(WINDOW)).expect("ring-up");
    let coast = |x: &Bench| {
        let t = measure(x, Deck::Stop(None), Run::of(WINDOW)).expect("coast");
        Stop::of(x, &t.cycles(x), t.stored(x, 0))
    };
    let steady = |x: &Bench| {
        let t = measure(x, Deck::Steady, steady_run()).expect("steady");
        Steady::of(x, &t.cycles(x), STEADY.1)
    };
    let (rr, rh) = (ring(&b), ring(&half));
    let (lr, lh) = (lost(&rr.cycles(&b)), lost(&rh.cycles(&half)));
    let (cr, ch) = (coast(&b), coast(&half));
    let (sr, sh) = (steady(&b), steady(&half));
    let (tr, th) = (cr.tau.expect("1/e"), ch.tau.expect("1/e"));
    let z = measure(&b, Deck::Ringup(0.0), Run::of(50)).expect("no sustainer");
    let peak = z.v.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    let sn = steady(&none);
    let (_, rms) = targets(&b);
    let share = 0.5 * b.load.c * rms * rms;
    let drop = sr.stored_ac - sn.stored_ac;
    println!("| Mutant | Quantity | Reference | Mutant | Ratio / check |\n|---|---|---|---|---|");
    println!(
        "| half Q | τ_coast (cycles) | {tr:.1} | {th:.1} | {:.3} |",
        th / tr
    );
    println!(
        "| half Q | steady motional loss (fJ/cycle) | {:.4} | {:.4} | {:.3} |",
        sr.motional * 1e15,
        sh.motional * 1e15,
        sh.motional / sr.motional
    );
    println!(
        "| half Q | ring-up loss, first {WINDOW} cycles (pJ) | {:.3} | {:.3} | {:.3} |",
        lr * 1e12,
        lh * 1e12,
        lh / lr
    );
    println!(
        "| no sustainer | peak abs v(n), {} cycles from cold (V) | – | {peak:.1e} | < 1e-9 |",
        50
    );
    println!(
        "| no data load | steady stored above DC (pJ) | {:.4} | {:.4} | drop {:.4} pJ vs ½ C_L V_rms² {:.4} pJ ({:+.3}%) |",
        sr.stored_ac * 1e12,
        sn.stored_ac * 1e12,
        drop * 1e12,
        share * 1e12,
        100.0 * rel(drop, share)
    );
    assert!(th / tr > 0.45 && th / tr < 0.6, "{tr} {th}");
    assert!(rel(sh.motional / sr.motional, 2.0).abs() < 0.01);
    assert!(lh > 1.2 * lr, "{lr:e} {lh:e}");
    assert!(peak < 1e-9, "{peak:e}");
    assert!(rel(drop, share).abs() < 0.01, "{drop:e} {share:e}");
    ngspice::assert_budget_kept();
}
