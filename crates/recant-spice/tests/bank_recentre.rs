//! The waveform target on the picks' own `SRAM` device (issue #510, item
//! 1), on the OLD window (it ends with the run and holds the ideal helper
//! clamp's end jump, issue #514; the steady figures: `tests/steady_recentre.rs`,
//! issue #517): the end-effect figures of single harmonic errors (step 1), the target search under the function constraints (step 3)
//! and the tolerances at the target the code keeps (step 5). The bench is
//! [`vf::bench`]'s calibrated `SRAM` device with the block's kept card
//! (asserted), `bank_margin`'s 2LAL buffer, at `SRAM 0.70 V` on the
//! `10 MHz` ramp and `SRAM 0.60 V` on the `1 MHz` ramp. Run with
//! `cargo test --release -p recant-spice --test bank_recentre -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_margins as ms;
use recant_spice::bank_split::{self as sp, ROLES, Split, TICK_NAMES};
use recant_spice::bank_target::{self as bt, Params};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::harmonic_shape::Shape as Wave;
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self as vf, Cond};

/// The cell bench's store (shared with tests/bank_margin.rs).
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
/// The co-simulation store (its `bench.tsv` holds the device fit).
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
/// ngspice runs at once.
const WORKERS: usize = 2;

/// The picks: label, supply, ramp.
const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

/// #506's 4 single errors that lower the energy at `10 MHz`.
const LOWERING: [Error; 4] = [
    Error::Phase(7, 20.0),
    Error::Amp(3, 5.0),
    Error::Phase(5, -5.0),
    Error::Amp(9, 50.0),
];

/// The pick's own `SRAM` bench: its card is the block's (asserted).
fn sram_bench() -> Bench {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    std::fs::create_dir_all(COSIM).unwrap();
    let b = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let card = model_text(b.tools()).unwrap();
    assert_eq!(
        fingerprint(&card),
        KEPT[0].1,
        "the bench's card is the block's"
    );
    b
}

/// The runs `jobs` on bench `b`, [`WORKERS`] at once.
fn run(b: &Bench, on: (Flavor, f64), jobs: &[(f64, Option<Error>)]) -> Vec<Point> {
    jobs.chunks(WORKERS)
        .flat_map(|ch| bm::measure_on(b, on, MARGIN.as_ref(), ch).unwrap())
        .collect()
}

/// The trapezoid's delivered energy per op at `ramp`, J (`D`).
fn d_of(pts: &[Point], ramp: f64) -> f64 {
    let t = pts
        .iter()
        .find(|x| x.ramp == ramp && x.error.is_none())
        .unwrap();
    t.outcome.power_clock().delivered / t.outcome.ops as f64
}

fn mv(x: f64, vdd: f64) -> f64 {
    1e3 * x * vdd
}

/// Issue #517: renamed from `why_single_errors_lower_the_sram_bench_energy`.
/// On the old window the 4 errors lower the energy, by the end effect; on
/// the steady window 3 of the 4 RAISE it (`tests/steady_recentre.rs`).
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_old_window_lowers_single_errors_by_its_end_effect() {
    let b = sram_bench();
    let mut fails = Vec::new();
    for (label, vdd, ramp) in PICKS {
        let mut jobs = vec![(ramp, None), (ramp, Some(Error::None))];
        jobs.extend(LOWERING.map(|e| (ramp, Some(e))));
        let pts = run(&b, (Flavor::Sram, vdd), &jobs);
        let d = d_of(&pts, ramp);
        let rc = ramp / Timing::new(vdd, ramp).cycle();
        // the metered splits, 2 at a time
        let waves: Vec<Option<Error>> = jobs.iter().map(|j| j.1).collect();
        let splits: Vec<Split> = waves
            .chunks(WORKERS)
            .flat_map(|ch| {
                std::thread::scope(|s| {
                    let hs: Vec<_> = ch
                        .iter()
                        .map(|e| {
                            let t = Timing::new(vdd, ramp)
                                .with_shape(e.map_or(Shape::Trapezoid, Error::shape));
                            let b = &b;
                            s.spawn(recant_meter::carry(move || {
                                sp::measure(b, Flavor::Sram, MARGIN.as_ref(), &t)
                            }))
                        })
                        .collect();
                    hs.into_iter()
                        .map(|h| h.join().unwrap().unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        eprintln!(
            "### {label}: D {:.4} aJ per op (the trapezoid's clock delivered)",
            d * 1e18
        );
        let nom = splits[1];
        let pt = |x: f64| 100.0 * x / d;
        eprintln!(
            "  | wave | ΔE/D vs nominal (pt) | Δclock net | Δdata net | Δclamps net | Δsupply net | ΔD (pt of D) | Δ ramps (ticks 1, 5) | Δ switching (ticks 0, 6) | Δ flats (2–4, 7) | Δ T-gate NMOS / PMOS / clamp |"
        );
        for (w, s) in waves.iter().zip(&splits) {
            if !s.conserved(CONSERVED) {
                fails.push(format!(
                    "{label} {w:?}: devices {} + loads {} vs net {}",
                    s.devices(),
                    s.loads,
                    s.net()
                ));
            }
            let (k, k0) = (s.kinds(), nom.kinds());
            eprintln!(
                "  | {w:?} | {:+.4} | {:+.4} | {:+.4} | {:+.4} | {:+.5} | {:+.3} | {:+.4} | {:+.4} | {:+.4} | {:+.4} / {:+.4} / {:+.4} |",
                pt(s.net() - nom.net()),
                pt(s.sources[0] - nom.sources[0]),
                pt(s.sources[1] - nom.sources[1]),
                pt(s.sources[2] - nom.sources[2]),
                pt(s.sources[3] - nom.sources[3]),
                pt(s.delivered - nom.delivered),
                pt(k[0] - k0[0]),
                pt(k[1] - k0[1]),
                pt(k[2] - k0[2]),
                pt(s.roles[0] - nom.roles[0]),
                pt(s.roles[1] - nom.roles[1]),
                pt(s.roles[2] - nom.roles[2]),
            );
        }
        eprintln!("  nominal's loss by tick (pt of D):");
        for (j, e) in nom.ticks.iter().enumerate() {
            eprintln!("    tick {j} ({}): {:.4}", TICK_NAMES[j], pt(*e));
        }
        eprintln!(
            "  nominal's loss by role (pt of D): {}",
            ROLES
                .iter()
                .zip(nom.roles)
                .map(|(r, e)| format!("{r} {:.4}", pt(e)))
                .collect::<Vec<_>>()
                .join(", ")
        );
        // the stored runs' rise agrees with the metered run's; every error's
        // drop is at least 85 % in the clamp NMOS (10 MHz: 0.109–0.314 pt;
        // 1 MHz: 0.088–0.254 pt; the trapezoid's −1.233 / −1.149 pt: 96 % /
        // 97 %)
        for (w, s) in waves.iter().zip(&splits) {
            let (de, dc) = (s.net() - nom.net(), s.roles[2] - nom.roles[2]);
            if *w != Some(Error::None) && (dc > -0.0008 * d || dc > 0.85 * de) {
                fails.push(format!(
                    "{label} {w:?}: clamp {:+.4} of {:+.4} pt",
                    pt(dc),
                    pt(de)
                ));
            }
        }
        for (w, s) in waves.iter().zip(&splits).skip(2) {
            let r = bm::rise(&pts, ramp, w.unwrap()).unwrap();
            let m = (s.net() - nom.net()) / d;
            if (r - m).abs() > 1e-6 || r >= 0.0 {
                fails.push(format!("{label} {w:?}: stored {r} metered {m}"));
            }
            eprintln!(
                "  {w:?}: stored rise {:+.4} pt, metered {:+.4} pt",
                100.0 * r,
                100.0 * m
            );
        }
        // the waves
        eprintln!(
            "  | wave | peak / trough (mV) | flat top mean / min (mV) | flat bottom mean / max (mV) | swing (mV) | edge slope (V per rad) | 10–90 % (° of cycle) | 50 % rise / fall shift (° of cycle) |"
        );
        for w in waves.iter().skip(1) {
            let s = Wave::of(&w.unwrap().bank(), rc);
            eprintln!(
                "  | {w:?} | {:+.2} / {:+.2} | {:.2} / {:.2} | {:+.2} / {:+.2} | {:.2} | {:.4} | {:.3} | {:+.3} / {:+.3} |",
                mv(s.peak - 1.0, vdd),
                mv(s.trough, vdd),
                mv(s.top_mean, vdd),
                mv(s.top_min, vdd),
                mv(s.bottom_mean, vdd),
                mv(s.bottom_max, vdd),
                mv(s.swing(), vdd),
                s.slope * vdd,
                s.rise_10_90.to_degrees(),
                s.mid.to_degrees(),
                s.mid_fall.to_degrees()
            );
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The timing of wave `e` (`None`: the trapezoid) at a pick.
fn timing(vdd: f64, ramp: f64, e: Option<Error>) -> Timing {
    Timing::new(vdd, ramp).with_shape(e.map_or(Shape::Trapezoid, Error::shape))
}

/// The largest gap between the metered devices and loads and the sources'
/// net, a fraction of the net (issue #510's review: the identity holds to
/// rounding once the loads are metered).
const CONSERVED: f64 = 1e-6;

/// The mixed splits `(rail, gates)` on bench `b`, 2 at a time; every run
/// conserves energy ([`CONSERVED`]).
fn mixed(b: &Bench, vdd: f64, ramp: f64, pairs: &[(Option<Error>, Option<Error>)]) -> Vec<Split> {
    pairs
        .chunks(WORKERS)
        .flat_map(|ch| {
            std::thread::scope(|s| {
                let hs: Vec<_> = ch
                    .iter()
                    .map(|&(r, g)| {
                        let (r, g) = (timing(vdd, ramp, r), timing(vdd, ramp, g));
                        s.spawn(recant_meter::carry(move || {
                            sp::measure_mixed(b, Flavor::Sram, MARGIN.as_ref(), (&r, &g))
                        }))
                    })
                    .collect();
                hs.into_iter()
                    .map(|h| h.join().unwrap().unwrap())
                    .collect::<Vec<_>>()
            })
        })
        .inspect(|x: &Split| {
            assert!(
                x.conserved(CONSERVED),
                "a mixed run: devices {} + loads {} against the net {}",
                x.devices(),
                x.loads,
                x.net()
            )
        })
        .collect()
}

/// Issue #517: renamed from `which_wave_carries_the_saving`. The saving
/// in the gate drives is the old window's end effect; on the steady window
/// see `tests/steady_recentre.rs`.
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_old_window_puts_its_end_effect_saving_in_the_gate_drives() {
    let b = sram_bench();
    let mut fails = Vec::new();
    let nom = Some(Error::None);
    for (label, vdd, ramp) in PICKS {
        let mut pairs = vec![(nom, nom), (None, None), (None, nom), (nom, None)];
        for e in LOWERING {
            pairs.extend([(Some(e), nom), (nom, Some(e)), (Some(e), Some(e))]);
        }
        let s = mixed(&b, vdd, ramp, &pairs);
        let d = d_of(
            &run(&b, (Flavor::Sram, vdd), &[(ramp, None), (ramp, nom)]),
            ramp,
        );
        let pt = |x: f64| 100.0 * x / d;
        let dv = |k: usize| pt(s[k].net() - s[0].net());
        // nominal rail, trapezoid gate drives: at least 90 % of the
        // trapezoid's own drop (10 MHz −1.172 of −1.233 pt; 1 MHz −1.056
        // of −1.149 pt; tick/400, the old window. Issue #514: on a steady
        // cycle at tick/3200 the trapezoid gate drives move nominal by
        // +0.0051 / +0.0446 pt, tests/bank_steady.rs)
        if dv(3) > 0.9 * dv(1) {
            fails.push(format!(
                "{label}: nominal rail, trapezoid gates {} of {}",
                dv(3),
                dv(1)
            ));
        }
        // per error: the gate drives alone lower the energy (by 0.064 pt or
        // more) and the rail alone lowers it by at most 0.06 pt (it raises
        // it for 3 of the 4 errors), always less than the gate drives do
        for (n, e) in LOWERING.iter().enumerate() {
            let (rail, gates) = (dv(4 + 3 * n), dv(5 + 3 * n));
            let up = n < 3;
            if gates > -0.06 || rail < -0.06 || (up && rail <= 0.0) || rail <= gates {
                fails.push(format!(
                    "{label} {e:?}: rail alone {rail:+.4}, gate drives alone {gates:+.4}"
                ));
            }
        }
        eprintln!("### {label}: (rail wave, gate-drive wave) against (nominal, nominal), pt of D");
        eprintln!(
            "  | rail | gates | ΔE/D | Δclock net | Δclamps net | Δdata net | Δ clamp NMOS | Δ T-gates | ΔD |"
        );
        for ((r, g), x) in pairs.iter().zip(&s) {
            let n = &s[0];
            eprintln!(
                "  | {r:?} | {g:?} | {:+.4} | {:+.4} | {:+.4} | {:+.4} | {:+.4} | {:+.4} | {:+.3} |",
                pt(x.net() - n.net()),
                pt(x.sources[0] - n.sources[0]),
                pt(x.sources[2] - n.sources[2]),
                pt(x.sources[1] - n.sources[1]),
                pt(x.roles[2] - n.roles[2]),
                pt(x.roles[0] + x.roles[1] - n.roles[0] - n.roles[1]),
                pt(x.delivered - n.delivered),
            );
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// One pick's search: the bench, the trapezoid's outcome, `D`.
struct Pick<'a> {
    b: &'a Bench,
    vdd: f64,
    ramp: f64,
    base: recant_spice::s2lal_bench::Outcome,
    d: f64,
}

impl Pick<'_> {
    fn new(b: &Bench, vdd: f64, ramp: f64) -> Pick<'_> {
        let pts = run(b, (Flavor::Sram, vdd), &[(ramp, None)]);
        let d = d_of(&pts, ramp);
        Pick {
            b,
            vdd,
            ramp,
            base: pts[0].outcome.clone(),
            d,
        }
    }

    fn rc(&self) -> f64 {
        self.ramp / Timing::new(self.vdd, self.ramp).cycle()
    }

    /// ΔE/D against the trapezoid of each point (`None`: the cell fails C1).
    fn eval(&self, ps: &[Params]) -> Vec<Option<f64>> {
        let jobs: Vec<_> = ps
            .iter()
            .map(|p| (self.ramp, Some(Error::Target(bt::bank_of(p)))))
            .collect();
        run(self.b, (Flavor::Sram, self.vdd), &jobs)
            .iter()
            .map(|x| {
                let o = &x.outcome;
                (o.functional() && o.tracks()).then(|| (o.per_op() - self.base.per_op()) / self.d)
            })
            .collect()
    }

    fn ok(&self, p: &Params) -> bool {
        bt::meets(&bt::bank_of(p), self.rc(), self.vdd).is_ok()
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn a_cell_bench_search_of_the_target_on_the_picks_device_old_window() {
    let b = sram_bench();
    let nom = Some(Error::None);
    let mut fails = Vec::new();
    // the found points, their and nominal's ΔE/D (pt), the rail alone (pt),
    // at the code's step tick/400 with the bench's old window. Issue #514:
    // that window holds the helper clamp's end effect on the bank's wave;
    // on a steady cycle nominal is 0.0863 / 0.0788 pt and the target rises
    // +0.0930 / −0.0021 pt over it (tests/bank_end_effect.rs,
    // bank_end_effect::END)
    let want = [
        (bt::SEARCHED_070, 0.5214, 1.2331, 0.0761),
        (bt::SEARCHED_060, 0.4509, 1.1491, -0.0103),
    ];
    for ((label, vdd, ramp), w) in PICKS.into_iter().zip(want) {
        let pk = Pick::new(&b, vdd, ramp);
        let v0 = pk.eval(&[[0.0; 8]])[0].unwrap();
        let t0 = std::time::Instant::now();
        let mut eval = |ps: &[Params]| pk.eval(ps);
        let f = bt::search([0.0; 8], v0, &|p| pk.ok(p), &mut eval);
        let pt = |x: f64| 100.0 * x;
        eprintln!(
            "### {label}: nominal ΔE/D {:.4} pt (vs the trapezoid); found {:?} at {:.4} pt: {:+.4} pt of D against nominal ({:+.1} % of nominal's loss over the trapezoid); {} runs{}, {:.0} s",
            pt(v0),
            f.best,
            pt(f.value),
            pt(f.value - v0),
            100.0 * (f.value - v0) / v0,
            f.runs,
            if f.capped { " (CAPPED)" } else { "" },
            t0.elapsed().as_secs_f64()
        );
        for (i, x, v) in &f.moves {
            eprintln!("    move: parameter {i} → {x}, {:.4} pt", pt(*v));
        }
        // the second order around it
        let near = bt::around(&f.best);
        let admitted: Vec<_> = near.iter().filter(|n| pk.ok(&n.2)).collect();
        let vals = pk.eval(&admitted.iter().map(|n| n.2).collect::<Vec<_>>());
        let mut all = Vec::new();
        for (i, d, q) in &near {
            let v = admitted
                .iter()
                .position(|n| n.2 == *q)
                .and_then(|k| vals[k]);
            let why = bt::meets(&bt::bank_of(q), pk.rc(), vdd).err();
            eprintln!(
                "    around: parameter {i} {d:+}: {}",
                match (v, &why) {
                    (Some(v), _) => format!("{:+.4} pt", pt(v - f.value)),
                    (None, Some(w)) => format!("not run ({w})"),
                    (None, None) => "the cell fails C1".into(),
                }
            );
            all.push(v);
        }
        eprintln!(
            "  no coordinate step of ±1/±2 gains 0.005 pt: {}",
            bt::no_step_gains(f.value, &all)
        );
        let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
        if f.best != w.0 || !near(pt(f.value), w.1) || !near(pt(v0), w.2) || f.capped {
            fails.push(format!(
                "{label}: found {:?} at {} (nominal {v0})",
                f.best, f.value
            ));
        }
        // no coordinate step of ±1/±2 gains 0.005 pt, and at least 8 steps
        // are refused by C2–C4 (the constraints' edge)
        if !bt::no_step_gains(f.value, &all) || all.iter().filter(|v| v.is_none()).count() < 8 {
            fails.push(format!("{label}: around {all:?}"));
        }
        // the found target's rail alone and gate drives alone
        let tg = Some(Error::Target(bt::bank_of(&f.best)));
        let s = mixed(&b, vdd, ramp, &[(nom, nom), (tg, nom), (nom, tg), (tg, tg)]);
        let dd = pk.d;
        // the rail alone does not carry the gain; the gate drives do
        let (rail, gates) = (
            pt((s[1].net() - s[0].net()) / dd),
            pt((s[2].net() - s[0].net()) / dd),
        );
        if !near(rail, w.3) || gates > 0.9 * pt(f.value - v0) {
            fails.push(format!(
                "{label}: rail alone {rail}, gate drives alone {gates}"
            ));
        }
        eprintln!(
            "  mixed decks vs (nominal, nominal): rail alone {:+.4} pt, gate drives alone {:+.4} pt, both {:+.4} pt",
            pt((s[1].net() - s[0].net()) / dd),
            pt((s[2].net() - s[0].net()) / dd),
            pt((s[3].net() - s[0].net()) / dd)
        );
        let w = Wave::of(&bt::bank_of(&f.best), pk.rc());
        eprintln!(
            "  the wave: peak {:+.2} mV, flat top {:.2} / min {:.2} mV, flat bottom {:+.2} / max {:+.2} mV, 10–90 % {:.3}°, 50 % shift {:+.3}° / {:+.3}°",
            mv(w.peak - 1.0, vdd),
            mv(w.top_mean, vdd),
            mv(w.top_min, vdd),
            mv(w.bottom_mean, vdd),
            mv(w.bottom_max, vdd),
            w.rise_10_90.to_degrees(),
            w.mid.to_degrees(),
            w.mid_fall.to_degrees()
        );
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The joint shares tried in order (the run notes, step 5).
const SHARES: [f64; 3] = [0.15, 0.1, 0.05];

/// The joint error at `share` of every margin of `set`, signs `pf`/`af`.
fn joint(set: ms::Set, share: f64, pf: u8, af: u8) -> Error {
    Error::Joint {
        set,
        phase: share,
        amp: share,
        pflip: pf,
        aflip: af,
    }
}

fn show(s: &ms::Set) -> String {
    s.iter()
        .map(|(k, p, a)| format!("{k}: {p:.1}° / {:.1} %", 100.0 * a))
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_absolute_budget_at_the_kept_target() {
    let mut fails = Vec::new();
    // A per pick (fraction of D), as measured
    let want_a = [0.00433, 0.01712];
    let lvt = Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2);
    let b = sram_bench();
    for (i, (label, vdd, ramp)) in PICKS.into_iter().enumerate() {
        let l = run(
            &lvt,
            (FLAVOR, VDD),
            &[
                (ramp, None),
                (ramp, Some(Error::None)),
                (ramp, Some(Error::Phase(3, 2.0))),
            ],
        );
        let a = recant_spice::steady_lvt::END_EFFECT_LVT.even
            * bm::rise(&l, ramp, Error::Phase(3, 2.0)).unwrap();
        let mut jobs = vec![(ramp, None)];
        jobs.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
        let pts = run(&b, (Flavor::Sram, vdd), &jobs);
        let cs = ms::curves(&pts, ramp).unwrap();
        let set = ms::set_at(&cs, a);
        let own = &ms::END_EFFECT[i];
        eprintln!(
            "### {label}: A = {a:.5} of D ({} × the LVT 2° rise)",
            recant_spice::steady_lvt::END_EFFECT_LVT.even
        );
        eprintln!("  tolerances at A: {}", show(&set));
        let dev = &ms::END_EFFECT_D[i];
        if set != dev.set || (a - want_a[i]).abs() > 1e-5 {
            fails.push(format!("{label}: A {a}, set {set:?}"));
        }
        eprintln!("  reading (b), the 3rd's +2° unit: {}", show(&own.set));
        for (k, c) in bm::HARMONICS.iter().zip(&cs) {
            let s: Vec<String> = c.iter().map(|x| format!("{:.1}", ms::side(x, a))).collect();
            eprintln!(
                "    k={k}: at A, phase + / − {} / {}°, amplitude + / − {} / {} %",
                s[0], s[1], s[2], s[3]
            );
        }
        // the joint budget at A
        for share in SHARES {
            let js: Vec<_> = (0..16u8)
                .flat_map(|pf| (0..16u8).map(move |af| (pf, af)))
                .map(|(pf, af)| (ramp, Some(joint(set, share, pf, af))))
                .collect();
            let mut all = vec![(ramp, None), (ramp, Some(Error::None))];
            all.extend(js);
            let jp = run(&b, (Flavor::Sram, vdd), &all);
            let worst = (0..16u8)
                .flat_map(|pf| (0..16u8).map(move |af| (pf, af)))
                .map(|(pf, af)| ms::rise_of(&jp, ramp, joint(set, share, pf, af)).unwrap())
                .fold(f64::MIN, f64::max);
            eprintln!(
                "  joint {share}: worst pattern {worst:.5} of D = {:.3}× A; holds {}",
                worst / a,
                worst <= a
            );
            if share == dev.joint && ((worst / a - dev.worst).abs() > 5e-4 || worst > a) {
                fails.push(format!("{label}: joint {share} worst {}", worst / a));
            }
            if worst <= a {
                break;
            }
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
