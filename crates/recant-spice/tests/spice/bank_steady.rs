//! Issue #514 on steady cycles (after the review): the bench's old window
//! ends with the run, whose last cycle holds an off-period helper clamp on
//! the bank's wave (`bank_steady`). Here every deck runs one cycle past its
//! window (`bank_steady::AFTER`) and is split per cycle. The step study and
//! the four decks (rails / gate drives on the bank or the trapezoid), the
//! old window's two ops (the paired near-miss: the stored old figure is the
//! mean of a steady op and the end op), and the real `č` on steady cycles.
//! The rules are in the run notes (R1–R5), written before these runs. Run
//! with `cargo test --release -p recant-spice --test bank_steady -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_clampgen_bench::{self as cg, Real};
use recant_spice::bank_gate_drives as bgd;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_split::Split;
use recant_spice::bank_steady::{self as st, AFTER, Cycles};
use recant_spice::bank_step::{self as bs, MOVE, Step};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::s2lal_sweep::Bench;

const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const WORKERS: usize = 2;
const CONSERVED: f64 = 1e-6;
/// The finest step the rule may ask for.
const FINEST: u32 = 12800;

const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

/// The four decks `(rail on the bank, gate drives on the bank)`: a, b, c, d.
const DECKS: [(bool, bool); 4] = [(true, true), (true, false), (false, true), (false, false)];

fn timing(vdd: f64, ramp: f64, bank: bool) -> Timing {
    let s = if bank {
        Error::None.shape()
    } else {
        Shape::Trapezoid
    };
    Timing::new(vdd, ramp).with_shape(s)
}

/// `D` and the stored trapezoid's net per op (`ramp / 40`), as #510.
fn d_of(b: &Bench, vdd: f64, ramp: f64) -> f64 {
    let p = bm::measure_on(b, (Flavor::Sram, vdd), MARGIN.as_ref(), &[(ramp, None)]).unwrap();
    p[0].outcome.power_clock().delivered / p[0].outcome.ops as f64
}

/// The four decks' cycles at `step`, `after` cycles past the window, 2 at a
/// time; every cycle of every run conserves energy.
fn four(b: &Bench, (vdd, ramp): (f64, f64), step: Step, after: usize) -> Vec<Cycles> {
    try_four(b, (vdd, ramp), step, after)
        .into_iter()
        .map(|c| c.unwrap())
        .collect()
}

/// Each of the four decks' cycles, or ngspice's error (every deck is run
/// or read back: one deck's error does not hide the others).
fn try_four(
    b: &Bench,
    (vdd, ramp): (f64, f64),
    step: Step,
    after: usize,
) -> Vec<Result<Cycles, String>> {
    let out: Vec<Result<Cycles, String>> = DECKS
        .chunks(WORKERS)
        .flat_map(|ch| {
            std::thread::scope(|s| {
                let hs: Vec<_> = ch
                    .iter()
                    .map(|&(r, g)| {
                        let (r, g) = (timing(vdd, ramp, r), timing(vdd, ramp, g));
                        s.spawn(recant_meter::carry(move || {
                            st::measure_cycles(
                                b,
                                Flavor::Sram,
                                MARGIN.as_ref(),
                                (&r, &g),
                                (step, after),
                            )
                        }))
                    })
                    .collect();
                hs.into_iter()
                    .map(|h| h.join().unwrap())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for (k, c) in out.iter().enumerate() {
        if let Ok(c) = c {
            for (j, x) in c.per.iter().enumerate() {
                assert!(x.conserved(CONSERVED), "deck {k} cycle {j}: {x:?}");
            }
            assert!(c.functional(), "deck {k}: swing {}", c.swing);
        }
    }
    out
}

/// The nets of the four windows over `d`.
fn nets(c: &[&Cycles], d: f64) -> [f64; 4] {
    std::array::from_fn(|k| c[k].window().net() / d)
}

/// The steady check (R1): the net of cycle 1 against cycle 3 (the same
/// data element), fraction of `d`, worst over the decks that ran.
fn settle(c: &[&Cycles], d: f64) -> f64 {
    c.iter()
        .map(|x| ((x.per[3].net() - x.per[1].net()) / d).abs())
        .fold(0.0, f64::max)
}

/// The gate drives' term (c − d) at `tick/3200` by part, fractions of `d`:
/// the rails' net, T-gate NMOS, T-gate PMOS, clamp NMOS.
fn gate_parts(c: &[&Cycles], d: f64) -> [f64; 4] {
    let (x, y) = (c[2].window(), c[3].window());
    [
        x.sources[0] - y.sources[0],
        x.roles[0] - y.roles[0],
        x.roles[1] - y.roles[1],
        x.roles[2] - y.roles[2],
    ]
    .map(|v| v / d)
}

/// One pick's steady study: the steps, the nets per step, the steps whose
/// deck (d) is taken from the step before (ngspice stops it), the gate
/// drives' parts at `tick/3200`.
type Study = (Vec<u32>, Vec<[f64; 4]>, Vec<u32>, [f64; 4]);

fn study(pick: usize) -> Study {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    let (label, vdd, ramp) = PICKS[pick];
    let d = d_of(&b, vdd, ramp);
    let mut steps: Vec<u32> = bs::STEPS.to_vec();
    let (mut per, mut borrowed, mut parts) = (Vec::<[f64; 4]>::new(), Vec::new(), [0.0; 4]);
    let mut k = 0;
    while k < steps.len() {
        let t0 = std::time::Instant::now();
        let got = try_four(&b, (vdd, ramp), Step::trap(steps[k]), AFTER);
        let failed: Vec<usize> = (0..4).filter(|&i| got[i].is_err()).collect();
        let ran: Vec<&Cycles> = got.iter().filter_map(|c| c.as_ref().ok()).collect();
        let mut n = [0.0; 4];
        match failed[..] {
            [] => n = nets(&ran, d),
            // deck (d), the trapezoid, stops in ngspice past STEPS: it is the
            // same at every step run (asserted), so the step before stands in
            [3] if k >= bs::STEPS.len() => {
                let d0 = per[0][3];
                assert!(
                    per.iter().all(|x| (x[3] - d0).abs() <= 1e-6),
                    "{label}: deck d moves with the step"
                );
                for (i, c) in ran.iter().enumerate() {
                    n[i] = c.window().net() / d;
                }
                n[3] = per[k - 1][3];
                borrowed.push(steps[k]);
                eprintln!(
                    "  {label} tick/{}: deck (d) stops in ngspice; (d) taken from tick/{} ({:.5} pt, the same at every step)",
                    steps[k],
                    steps[k - 1],
                    100.0 * n[3]
                );
            }
            _ if k >= bs::STEPS.len() => {
                eprintln!(
                    "  {label} tick/{}: decks {failed:?} stop in ngspice; the study ends",
                    steps[k]
                );
                steps.truncate(k);
                break;
            }
            _ => panic!("{label} tick/{}: {failed:?} failed", steps[k]),
        }
        let s = settle(&ran, d);
        eprintln!(
            "  {label} tick/{}: {} steady runs, {:.1} s; cycle 1 against cycle 3 {:.5} pt",
            steps[k],
            ran.len(),
            t0.elapsed().as_secs_f64(),
            100.0 * s
        );
        assert!(s <= MOVE, "{label} tick/{}: not settled ({s})", steps[k]);
        if steps[k] == 3200 {
            parts = gate_parts(&ran, d);
        }
        per.push(n);
        k += 1;
        if k == steps.len() && k >= 2 && steps[k - 1] < FINEST {
            let moved = (0..4).any(|i| (per[k - 1][i] - per[k - 2][i]).abs() > MOVE);
            if moved {
                steps.push(2 * steps[k - 1]);
            }
        }
    }
    eprintln!("### {label}: steady window, points of D");
    eprintln!(
        "  | step | (a) | (b) | (c) | (d) | rail b − d | gate drives c − d | both a − d | interaction |"
    );
    for (n, x) in steps.iter().zip(&per) {
        let t = bgd::terms(*x);
        eprintln!(
            "  | tick/{n} | {:.4} | {:.4} | {:.4} | {:.4} | {:+.4} | {:+.4} | {:+.4} | {:+.4} |",
            100.0 * x[0],
            100.0 * x[1],
            100.0 * x[2],
            100.0 * x[3],
            100.0 * t[0],
            100.0 * t[1],
            100.0 * t[2],
            100.0 * t[3]
        );
    }
    for i in 0..4 {
        let fs: Vec<(u32, f64)> = steps
            .iter()
            .zip(&per)
            .map(|(n, x)| (*n, bgd::terms(*x)[i]))
            .collect();
        eprintln!(
            "  term {i} converges at {:?}",
            bs::converged_at(&fs, MOVE).map(|n| format!("tick/{n}"))
        );
    }
    eprintln!(
        "  the gate drives' term at tick/3200 by part (pt): rails {:+.4}, T-gate NMOS {:+.4}, T-gate PMOS {:+.4}, clamp NMOS {:+.4}",
        100.0 * parts[0],
        100.0 * parts[1],
        100.0 * parts[2],
        100.0 * parts[3]
    );
    (steps, per, borrowed, parts)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_four_decks_on_steady_cycles_ten_mhz() {
    let (steps, per, borrowed, parts) = study(0);
    bgd::check_steady(0, (&steps, &per), (&borrowed, parts)).unwrap();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_four_decks_on_steady_cycles_one_mhz() {
    let (steps, per, borrowed, parts) = study(1);
    bgd::check_steady(1, (&steps, &per), (&borrowed, parts)).unwrap();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_old_window_is_a_steady_op_and_the_runs_end_op() {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    for (pick, (label, vdd, ramp)) in PICKS.into_iter().enumerate() {
        let d = d_of(&b, vdd, ramp);
        for n in [400, 3200] {
            let step = Step::trap(n);
            let old = four(&b, (vdd, ramp), step, 0);
            let steady = four(&b, (vdd, ramp), step, AFTER);
            // the old window reproduces this slice's stored old rows
            let rows: Vec<Split> = DECKS
                .iter()
                .map(|&(r, g)| {
                    let (r, g) = (timing(vdd, ramp, r), timing(vdd, ramp, g));
                    bs::measure(&b, Flavor::Sram, MARGIN.as_ref(), (&r, &g), step).unwrap()
                })
                .collect();
            eprintln!(
                "### {label}, tick/{n}: old window (op 1 steady, op 2 the run's end) against the steady window, points of D"
            );
            eprintln!(
                "  | deck | old window | old op 1 | old op 2 | steady window | steady op 1 | steady op 2 | č net old op 2 | č net steady op 2 |"
            );
            for k in 0..4 {
                let (o, s) = (&old[k], &steady[k]);
                let pt = |x: &Split| 100.0 * x.net() / d;
                assert!(
                    (o.window().net() - rows[k].net()).abs() <= 2e-6 * d,
                    "{label} deck {k}: {} against the stored {}",
                    o.window().net(),
                    rows[k].net()
                );
                assert!(
                    (o.per[2].net() - s.per[2].net()).abs() <= MOVE * d,
                    "{label} deck {k} op 1"
                );
                eprintln!(
                    "  | {} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} |",
                    ["a", "b", "c", "d"][k],
                    pt(&o.window()),
                    pt(&o.per[2]),
                    pt(&o.per[3]),
                    pt(&s.window()),
                    pt(&s.per[2]),
                    pt(&s.per[3]),
                    100.0 * o.per[3].sources[2] / d,
                    100.0 * s.per[3].sources[2] / d
                );
            }
            if n == 3200 {
                bgd::check_old_parts(pick, &old, &steady, d).unwrap();
            }
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn a_real_helper_clamp_on_steady_cycles() {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    for (pick, (label, vdd, ramp)) in PICKS.into_iter().enumerate() {
        let d = d_of(&b, vdd, ramp);
        let r: Vec<Real> = std::thread::scope(|s| {
            let hs: Vec<_> = [false, true]
                .iter()
                .map(|&bank| {
                    let t = timing(vdd, ramp, bank);
                    let b = &b;
                    s.spawn(recant_meter::carry(move || {
                        cg::measure(b, Flavor::Sram, MARGIN.as_ref(), &t, (bgd::STEP, AFTER))
                    }))
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap().unwrap()).collect()
        });
        let ideal = four(&b, (vdd, ramp), bgd::STEP, AFTER);
        let pt = |x: f64| 100.0 * x / d;
        eprintln!(
            "### {label}, tick/{}, steady window: the real č (points of D)",
            bgd::STEP.per_tick
        );
        eprintln!(
            "  | wave | logic / helper tracks | helper worst (% Vdd) | cell | č into the cell | generator per gate (SHARE 10) | per op | ring per cycle (aJ) |"
        );
        for (k, x) in r.iter().enumerate() {
            assert!(x.conserved(CONSERVED), "{label} {k}: {x:?}");
            eprintln!(
                "  | {} | {:?} | {:.2} | {:.4} | {:.4} | {:.4} | {:.4} | {:.2} |",
                ["trapezoid", "bank"][k],
                x.valid(),
                100.0 * x.helper_track,
                pt(x.split.devices() + x.split.loads),
                pt(x.split.sources[2]),
                pt(x.generator()),
                pt(x.per_op()),
                1e18 * x.ring
            );
        }
        let cell =
            pt(r[1].split.devices() + r[1].split.loads - r[0].split.devices() - r[0].split.loads);
        let ideal_extra = 100.0 * (ideal[0].window().net() - ideal[3].window().net()) / d;
        // [model] the generator's share at other SHAREs, the ring's energy held
        let at = |share: f64| pt((r[1].ring - r[0].ring) / (8.0 * share));
        eprintln!(
            "  bank over trapezoid: ideal č {ideal_extra:+.4} pt; real č: cell {cell:+.4} pt, generator per gate {:+.4} pt (SHARE 10); [model] generator at SHARE 1 / 10 / 100: {:+.4} / {:+.4} / {:+.4} pt",
            pt(r[1].generator() - r[0].generator()),
            at(1.0),
            at(10.0),
            at(100.0)
        );
        bgd::check_real(pick, &r, ideal_extra / 100.0, d).unwrap();
    }
}
