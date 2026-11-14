//! The four decks and the real `č` of issue #514 with the OLD window (the
//! bench's second pass, which ends with the run): the run's last cycle holds
//! the ideal helper clamp's off-period end on the bank's wave
//! (`bank_steady`), so the gate-drive term here is that end effect, not a
//! steady loss. Kept as the record of the first commit's figures, asserted
//! from the stored runs; the steady figures are `tests/bank_steady.rs`'s.
//! The picks' own bench (`bank_step::pick_bench`), `bank_margin`'s 2LAL
//! buffer, at [`STEP`]. Run with
//! `cargo test --release -p recant-spice --test bank_gate_drives -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_clampgen_bench::{self as cg, Real};
use recant_spice::bank_gate_drives as bgd;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_split::Split;
use recant_spice::bank_step::{self as bs, Step};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::s2lal_sweep::Bench;

const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const WORKERS: usize = 2;
const CONSERVED: f64 = 1e-6;

/// The converged step of step 1 (`tests/bank_step.rs`).
const STEP: Step = bgd::STEP;

const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

fn timing(vdd: f64, ramp: f64, bank: bool) -> Timing {
    let s = if bank {
        Error::None.shape()
    } else {
        Shape::Trapezoid
    };
    Timing::new(vdd, ramp).with_shape(s)
}

/// `D`: the trapezoid's power-clock delivered energy per op (its stored
/// run at `ramp / 40`, as #510).
fn d_of(b: &Bench, vdd: f64, ramp: f64) -> f64 {
    let p = bm::measure_on(b, (Flavor::Sram, vdd), MARGIN.as_ref(), &[(ramp, None)]).unwrap();
    p[0].outcome.power_clock().delivered / p[0].outcome.ops as f64
}

/// The four decks `(rail on the bank, gate drives on the bank)`.
const DECKS: [(bool, bool); 4] = [(true, true), (true, false), (false, true), (false, false)];

/// The four splits of one pick, 2 at a time, each conserved.
fn four(b: &Bench, vdd: f64, ramp: f64) -> Vec<Split> {
    let out: Vec<Split> = DECKS
        .chunks(WORKERS)
        .flat_map(|ch| {
            std::thread::scope(|s| {
                let hs: Vec<_> = ch
                    .iter()
                    .map(|&(r, g)| {
                        let (r, g) = (timing(vdd, ramp, r), timing(vdd, ramp, g));
                        s.spawn(recant_meter::carry(move || {
                            bs::measure(b, Flavor::Sram, MARGIN.as_ref(), (&r, &g), STEP)
                        }))
                    })
                    .collect();
                hs.into_iter()
                    .map(|h| h.join().unwrap().unwrap())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for (k, x) in out.iter().enumerate() {
        assert!(x.conserved(CONSERVED), "deck {k}: {x:?}");
    }
    out
}

/// The parts of a split, in the order printed: rails, data drivers, helper
/// clamps, supply (sources); T-gate NMOS, T-gate PMOS, clamp NMOS, loads.
fn parts(s: &Split) -> [f64; 8] {
    [
        s.sources[0],
        s.sources[1],
        s.sources[2],
        s.sources[3],
        s.roles[0],
        s.roles[1],
        s.roles[2],
        s.loads,
    ]
}

const PARTS: [&str; 8] = [
    "rails",
    "data drivers",
    "helper clamps č",
    "supply",
    "T-gate NMOS",
    "T-gate PMOS",
    "clamp NMOS",
    "loads",
];

/// The terms against (d), fractions of `d`: rail, gate drives, both,
/// interaction; per part and for the net.
fn terms(s: &[Split], d: f64) -> [[f64; 9]; 4] {
    let v = |k: usize| {
        let p = parts(&s[k]);
        let mut a = [0.0; 9];
        a[..8].copy_from_slice(&p);
        a[8] = s[k].net();
        a.map(|x| x / d)
    };
    let (a, b, c, dd) = (v(0), v(1), v(2), v(3));
    [
        std::array::from_fn(|i| b[i] - dd[i]),
        std::array::from_fn(|i| c[i] - dd[i]),
        std::array::from_fn(|i| a[i] - dd[i]),
        std::array::from_fn(|i| a[i] - b[i] - c[i] + dd[i]),
    ]
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_four_decks_with_the_old_window_end_effect() {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    for (label, vdd, ramp) in PICKS {
        let d = d_of(&b, vdd, ramp);
        let s = four(&b, vdd, ramp);
        let t = terms(&s, d);
        eprintln!(
            "### {label}, tick/{}: points of D ({:.4} aJ per op)",
            STEP.per_tick,
            d * 1e18
        );
        eprintln!("  | deck | {} | net |", PARTS.join(" | "));
        for (k, x) in s.iter().enumerate() {
            let p = parts(x).map(|y| format!("{:.4}", 100.0 * y / d));
            eprintln!(
                "  | ({}) rail {}, gates {} | {} | {:.4} |",
                ["a", "b", "c", "d"][k],
                ["trapezoid", "bank"][usize::from(DECKS[k].0)],
                ["trapezoid", "bank"][usize::from(DECKS[k].1)],
                p.join(" | "),
                100.0 * x.net() / d
            );
        }
        for (name, row) in [
            "rail (b − d)",
            "gate drives (c − d)",
            "both (a − d)",
            "interaction (a − b − c + d)",
        ]
        .iter()
        .zip(t)
        {
            let p: Vec<String> = row.iter().map(|y| format!("{:+.4}", 100.0 * y)).collect();
            eprintln!("  | {name} | {} |", p.join(" | "));
        }
        eprintln!(
            "  the rail's share of the bank's extra loss: {:.1} %; the gate drives' {:.1} %; the interaction's {:.1} %",
            100.0 * t[0][8] / t[2][8],
            100.0 * t[1][8] / t[2][8],
            100.0 * t[3][8] / t[2][8]
        );
        // the stored runs give the pinned nets and terms (4 decimals)
        let pick = usize::from(vdd < 0.65);
        for (x, w) in s.iter().zip(bgd::OLD_FOUR[pick]) {
            assert!(
                (100.0 * x.net() / d - w).abs() <= 5.1e-5,
                "{label}: {} {w}",
                x.net() / d
            );
        }
        for (x, w) in t.iter().zip(bgd::OLD_TERMS[pick]) {
            assert!((100.0 * x[8] - w).abs() <= 5.1e-5, "{label}: {} {w}", x[8]);
        }
    }
}

/// The real-`č` runs of one pick, trapezoid then bank, 2 at once.
fn real(b: &Bench, vdd: f64, ramp: f64) -> Vec<Real> {
    std::thread::scope(|s| {
        let hs: Vec<_> = [false, true]
            .iter()
            .map(|&bank| {
                let t = timing(vdd, ramp, bank);
                s.spawn(recant_meter::carry(move || {
                    cg::measure(b, Flavor::Sram, MARGIN.as_ref(), &t, (STEP, 0))
                }))
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap().unwrap()).collect()
    })
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn a_real_helper_clamp_with_the_old_window() {
    let b = bs::pick_bench(&asap7::tools_dir(), COSIM.as_ref()).unwrap();
    for (label, vdd, ramp) in PICKS {
        let d = d_of(&b, vdd, ramp);
        let r = real(&b, vdd, ramp);
        let ideal = four(&b, vdd, ramp);
        let pt = |x: f64| 100.0 * x / d;
        eprintln!(
            "### {label}, tick/{}: the real č (points of D)",
            STEP.per_tick
        );
        eprintln!(
            "  | wave | logic / helper tracks | helper worst (% Vdd) | cell devices | cell loads | č into the cell | generator per gate | per op | ring per cycle (aJ) |"
        );
        for (k, x) in r.iter().enumerate() {
            assert!(x.conserved(CONSERVED), "{label} {k}: {x:?}");
            eprintln!(
                "  | {} | {:?} | {:.2} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} | {:.2} |",
                ["trapezoid", "bank"][k],
                x.valid(),
                100.0 * x.helper_track,
                pt(x.split.devices()),
                pt(x.split.loads),
                pt(x.split.sources[2]),
                pt(x.generator()),
                pt(x.per_op()),
                1e18 * x.ring
            );
        }
        let ideal_extra = (ideal[0].net() - ideal[3].net()) / d;
        let real_extra = (r[1].per_op() - r[0].per_op()) / d;
        let cell_extra =
            (r[1].split.devices() + r[1].split.loads - r[0].split.devices() - r[0].split.loads) / d;
        eprintln!(
            "  the bank's extra loss over the trapezoid: ideal č {:+.4} pt; real č {:+.4} pt (cell {:+.4}, generator per gate {:+.4})",
            100.0 * ideal_extra,
            100.0 * real_extra,
            100.0 * cell_extra,
            pt(r[1].generator() - r[0].generator())
        );
        // the pinned figures; the cell passes the logic check and every
        // helper tracks č within TRACK_TOL on both waves
        let (per_op, split) = bgd::OLD_REAL[usize::from(vdd < 0.65)];
        let got = [pt(r[0].per_op()), pt(r[1].per_op())];
        assert!(
            (got[0] - per_op[0]).abs() <= 5.1e-5 && (got[1] - per_op[1]).abs() <= 5.1e-5,
            "{got:?}"
        );
        assert!(
            (100.0 * cell_extra - split[0]).abs() <= 5.1e-5,
            "{cell_extra}"
        );
        assert!((pt(r[1].generator() - r[0].generator()) - split[1]).abs() <= 5.1e-5);
        assert!(r.iter().all(|x| x.valid() == [true, true]));
    }
}
