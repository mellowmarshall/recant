//! How far the bench's end effect reaches into merged figures (issue #514's
//! review, item E): the harmonic cell-bench figures of #510 and #506 with
//! the old window (the run's last cycle inside it) against the steady
//! window (`bank_steady::AFTER` cycle past it), metered, at the code's
//! `tick/400` and at `tick/3200`, beside the stored merged row. The rule is
//! R7 of the run notes, written before these runs. Nothing merged changes
//! here. Run with
//! `cargo test --release -p recant-spice --test bank_end_effect -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_end_effect as bgd;
use recant_spice::bank_margin::{self as bm, EVEN, Error, RAMPS};
use recant_spice::bank_steady::{self as st, AFTER};
use recant_spice::bank_step::{self as bs, Step};
use recant_spice::bank_target as bt;
use recant_spice::clocks::{Shape, Timing};
use recant_spice::lal2::Family;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_sweep::Bench;

const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const WORKERS: usize = 2;
const CONSERVED: f64 = 1e-6;

/// The waves of a pick's rows (`None`: the trapezoid).
fn waves(target: Option<bt::Params>) -> Vec<Option<Error>> {
    let mut v = vec![
        None,
        Some(Error::None),
        Some(Error::Phase(3, 2.0)),
        Some(Error::Phase(3, -2.0)),
        Some(Error::Even(EVEN)),
    ];
    if let Some(p) = target {
        v.extend([
            Some(Error::Phase(7, 20.0)),
            Some(Error::Amp(3, 5.0)),
            Some(Error::Phase(5, -5.0)),
            Some(Error::Amp(9, 50.0)),
            Some(Error::Target(bt::bank_of(&p))),
        ]);
    }
    v
}

/// One bench's rows: per wave, the stored merged ΔE/D over the trapezoid
/// (`tick/400`, the old window, unmetered), and the old and steady windows'
/// at `tick/400` and `tick/3200` (metered), fractions of `D`.
fn rows(b: &Bench, flavor: Flavor, (vdd, ramp): (f64, f64), ws: &[Option<Error>]) -> Vec<[f64; 5]> {
    let t = |e: Option<Error>| {
        Timing::new(vdd, ramp).with_shape(e.map_or(Shape::Trapezoid, Error::shape))
    };
    let jobs: Vec<(Option<Error>, Option<Error>)> = ws.iter().map(|&e| (None, e)).collect();
    let stored = bm::measure_on(
        b,
        (flavor, vdd),
        MARGIN.as_ref(),
        &jobs.iter().map(|j| (ramp, j.1)).collect::<Vec<_>>(),
    )
    .unwrap();
    let d = stored[0].outcome.power_clock().delivered / stored[0].outcome.ops as f64;
    let merged: Vec<f64> = stored
        .iter()
        .map(|p| bm::loss(&stored, p).unwrap())
        .collect();
    let mut runs = Vec::new();
    for n in [400, 3200] {
        for after in [0, AFTER] {
            let all: Vec<_> = ws
                .chunks(WORKERS)
                .flat_map(|ch| {
                    std::thread::scope(|s| {
                        let hs: Vec<_> = ch
                            .iter()
                            .map(|&e| {
                                let tt = t(e);
                                s.spawn(recant_meter::carry(move || {
                                    st::measure_cycles(
                                        b,
                                        flavor,
                                        MARGIN.as_ref(),
                                        (&tt, &tt),
                                        (Step::trap(n), after),
                                    )
                                }))
                            })
                            .collect();
                        hs.into_iter()
                            .map(|h| h.join().unwrap().unwrap())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            for c in &all {
                assert!(c.per.iter().all(|x| x.conserved(CONSERVED)));
            }
            let trap = all[0].window().net();
            runs.push(
                all.iter()
                    .map(|c| (c.window().net() - trap) / d)
                    .collect::<Vec<f64>>(),
            );
        }
    }
    (0..ws.len())
        .map(|i| [merged[i], runs[0][i], runs[1][i], runs[2][i], runs[3][i]])
        .collect()
}

fn show(label: &str, ws: &[Option<Error>], r: &[[f64; 5]]) {
    eprintln!("### {label}: ΔE/D over the trapezoid, points of D (rise over nominal in brackets)");
    eprintln!(
        "  | wave | merged row (tick/400) | old tick/400 | steady tick/400 | old tick/3200 | steady tick/3200 |"
    );
    for (w, x) in ws.iter().zip(r).skip(1) {
        let rise = |k: usize| 100.0 * (x[k] - r[1][k]);
        let cells: Vec<String> = (0..5)
            .map(|k| {
                if w == &Some(Error::None) {
                    format!("{:.4}", 100.0 * x[k])
                } else {
                    format!("{:.4} ({:+.4})", 100.0 * x[k], rise(k))
                }
            })
            .collect();
        eprintln!("  | {w:?} | {} |", cells.join(" | "));
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_end_effect_in_the_merged_sram_figures() {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    let picks = [
        ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0], bt::SEARCHED_070),
        ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1], bt::SEARCHED_060),
    ];
    for (k, (label, vdd, ramp, target)) in picks.into_iter().enumerate() {
        let ws = waves(Some(target));
        let r = rows(&b, Flavor::Sram, (vdd, ramp), &ws);
        show(label, &ws, &r);
        bgd::check_end(k, &r).unwrap();
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_end_effect_in_the_merged_lvt_figures() {
    // #269's bench, where bank_margin::DERIVED and the 0.34× even budget were derived
    let b = Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2);
    for (k, ramp) in RAMPS.into_iter().enumerate() {
        let ws = waves(None);
        let r = rows(&b, FLAVOR, (VDD, ramp), &ws);
        show(&format!("LVT {VDD} V, ramp {ramp:e} s"), &ws, &r);
        bgd::check_end(2 + k, &r).unwrap();
    }
}
