//! Issue #774 Gate 3, Step 0 (no ngspice): the 4-way rotated block's names
//! and topology, its decks' null inputs and restart seam, the `SIN` rails'
//! sign, the block-cal estimate, and the Step 1 / Step 2 GO rules with the
//! replay of the slow loop's decisions. The cached-store checks:
//! `bank_slow_block_symtree_g3_cached`.
use crate::bank_slow_block::{CM, LAW, LOOP};
use crate::bank_slow_block_symtree_g2_rule::held_by;
use recant_spice::bank::Design;
use recant_spice::bank_block_cal::{self as bk, Clocks, rot_block_bytes, sin_sum_at};
use recant_spice::bank_block_cal_run::{self as bcr, NO_EVENS};
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_rot::{STREAMS, block_chain, segment_chain};
use recant_spice::bank_even as be;
use recant_spice::bank_g3_replay::{self as rp, Strobes};
use recant_spice::bank_slow::Acc;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::{Bank, Even};
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_rot::{PREFIXES, null_shorts, rot4, seam_steps};
use recant_spice::lal2_chain_run as cr;
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_wire::Quantile;
use std::collections::BTreeSet;

/// Gate 2's recorded holds (README, issue #754).
pub(crate) const G2_HELD: [Option<usize>; 8] = [
    Some(511),
    Some(1535),
    None,
    Some(735),
    None,
    None,
    Some(927),
    Some(511),
];

/// Step 1's lines: `|dV0(0)|` (V), the high loop's η, the replay's share,
/// seg0's wall time (s).
pub(crate) const DV0_STEP1: f64 = 0.05e-3;
pub(crate) const ETA_STEP1: (f64, f64) = (0.978, 0.9865);
pub(crate) const MC_SHARE: f64 = 0.98;
/// Step 1.5's share at the pessimistic 1.5× `G_dc` ([`rp::G_DC_G3_HIGH`]).
pub(crate) const MC_SHARE_HIGH: f64 = 0.95;
pub(crate) const BY: usize = 1023;
pub(crate) const WALL_STEP1: f64 = 28.0 * 60.0;
/// Step 2's late `|dV0|` lock line, V.
pub(crate) const STEP2_LOCK: f64 = 0.15e-3;

/// What Step 1's GO rule reads.
#[derive(Clone)]
pub(crate) struct Step1 {
    /// Per rail, `dV0(0)`: seg0's mean `v0 − Vdd/2` over its steady
    /// cycles `8 .. 16`, V.
    pub(crate) dv0: Vec<f64>,
    /// The high loop's η `(slice, bank)` over seg0's cycles `1 .. 16`.
    pub(crate) eta: (f64, f64),
    /// The closed-loop replay's holds at seed 0 (`dV0(0)`, Gate 3's
    /// `G_dc`).
    pub(crate) held: Vec<Option<usize>>,
    /// The share of 200 seeds with every rail held by [`BY`] (the same).
    pub(crate) mc: f64,
    /// The same share at 1.5× `G_dc` ([`rp::G_DC_G3_HIGH`]; Step 1.5).
    pub(crate) mc_high: f64,
    /// Every run within `[50 %, 100 %]` of its estimate.
    pub(crate) budget: bool,
    /// The logic of block-cal Pass 1, Pass 2 ([`bcr::Pass::logic`]) and
    /// seg0 (functional, `used <= 1`, the four slices): each must pass.
    pub(crate) logic: [bool; 3],
    /// seg0's wall time, s.
    pub(crate) wall: f64,
}

/// Step 1's failures (none: GO).
pub(crate) fn step1_go(s: &Step1) -> Vec<String> {
    let mut f = Vec::new();
    if let Some((p, v)) = s.dv0.iter().enumerate().find(|x| x.1.abs() > DV0_STEP1) {
        f.push(format!("φ{p} |dV0(0)| {:.4} mV > 0.05", v.abs() * 1e3));
    }
    if s.eta.0 < ETA_STEP1.0 || s.eta.1 < ETA_STEP1.1 {
        f.push(format!(
            "η {:.5}/{:.5} under 0.978/0.9865",
            s.eta.0, s.eta.1
        ));
    }
    if held_by(&s.held, BY) != 8 {
        f.push(format!("seed 0 holds {}/8 by {BY}", held_by(&s.held, BY)));
    }
    if s.mc < MC_SHARE {
        f.push(format!("{:.1} % of seeds hold 8/8 (< 98 %)", 100.0 * s.mc));
    }
    if s.mc_high < MC_SHARE_HIGH {
        let pct = 100.0 * s.mc_high;
        f.push(format!("1.5× G_dc: {pct:.1} % of seeds hold 8/8 (< 95 %)"));
    }
    if !s.budget {
        f.push("a run outside [50 %, 100 %] of its estimate".into());
    }
    for (ok, what) in s.logic.iter().zip(["Pass 1", "Pass 2", "seg0"]) {
        if !ok {
            f.push(format!("{what}'s logic failed"));
        }
    }
    if s.wall > WALL_STEP1 {
        f.push(format!("seg0 took {:.0} s > 1,680 s", s.wall));
    }
    f
}

fn mean(x: &[f64]) -> f64 {
    x.iter().sum::<f64>() / x.len() as f64
}

/// What Step 2's GO rule reads (256 cycles or more).
#[derive(Clone)]
pub(crate) struct Step2 {
    /// Per rail, `dV0` per cycle, V.
    pub(crate) dv0: Vec<Vec<f64>>,
    /// Per rail, the dc counter's sign in each update window `0 .. 8`
    /// (cycles `0 .. 256`) at seed 0.
    pub(crate) dc: Vec<Vec<i64>>,
    /// Every segment's logic functional with `used <= 1`.
    pub(crate) logic: bool,
    /// The run's other failures (integrity, budget, ledger).
    pub(crate) fails: Vec<String>,
}

/// Step 2's three criteria (issue #774); its failures (none: GO).
///
/// 1. With `early`/`late` the mean `dV0` over cycles `0 .. 64` and
///    `192 .. 256`: every `|late| <= 0.15 mV`, and on a rail with
///    `|early| > 0.04 mV`, `|late| <= |early| + 0.03 mV`.
/// 2. On a rail whose dc counter keeps one sign in at least 85 % of the
///    windows `0 .. 8` (7 of 8): the mean `|dV0|` over `192 .. 256` below
///    that over `0 .. 64`, or at most 0.05 mV.
/// 3. Logic and every other check pass.
pub(crate) fn step2_go(s: &Step2) -> Vec<String> {
    let mut f = Vec::new();
    let abs = |v: &[f64]| mean(&v.iter().map(|x| x.abs()).collect::<Vec<_>>());
    for (p, v) in s.dv0.iter().enumerate() {
        let (e, l) = (&v[0..64], &v[192..256]);
        let (early, late) = (mean(e).abs(), mean(l).abs());
        if late > STEP2_LOCK {
            f.push(format!("φ{p} |late dV0| {:.4} mV > 0.15", late * 1e3));
        }
        if early > 0.04e-3 && late > early + 0.03e-3 {
            f.push(format!(
                "φ{p} diverges: |late| {:.4} > |early| {:.4} + 0.03 mV",
                late * 1e3,
                early * 1e3
            ));
        }
        let dc = &s.dc[p][..8];
        let most = [1, -1].map(|g| dc.iter().filter(|x| **x == g).count());
        let pinned = most.iter().any(|n| *n as f64 >= 0.85 * dc.len() as f64);
        if pinned && !(abs(l) < abs(e) || abs(l) <= 0.05e-3) {
            f.push(format!(
                "φ{p} dc one-signed {most:?}, mean |dV0| {:.4} → {:.4} mV",
                abs(e) * 1e3,
                abs(l) * 1e3
            ));
        }
    }
    if !s.logic {
        f.push("a segment's logic failed".into());
    }
    f.extend(s.fails.iter().cloned());
    f
}

/// The 10 MHz pick's design with #383's traps and its stage time.
pub(crate) fn design() -> (Design, f64) {
    let st = recant_spice::bank_trace::Stage::of_data().unwrap();
    let d = recant_spice::bank_cosim_run::design(0, &st);
    (be::with_traps(&d, CM), st.tau)
}

pub(crate) fn pair() -> recant_spice::devices::Pair {
    let d = |m: &str| recant_spice::devices::Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    recant_spice::devices::Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    }
}

#[test]
fn gate3_step0_names_and_topology() {
    let c = block_chain(18).unwrap();
    assert_eq!((c.cycles, c.signals[0].values.len()), (18, 20));
    assert!(c.symtree && !c.balanced);
    let names: BTreeSet<&str> = c.signals.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names.len(), 4 * 28, "unique signals");
    for p in PREFIXES {
        assert_eq!(p, p.to_ascii_lowercase());
        assert!(!(0..8).any(|d| p.contains(&format!("ph{d}")) || p.contains(&format!("cl{d}"))));
        let n = c.signals.iter().filter(|s| s.name.starts_with(p)).count();
        assert_eq!(n, 28, "{p}");
    }
    assert!(c.loads.iter().all(|l| l.ph < TICKS) && c.loads.len() == 28);
    let b = c.build(&pair(), Some(&wiring(Quantile::Median).unwrap()));
    assert_eq!(
        b.netlist.transistors(),
        4 * 556,
        "four K = 1 SymTree slices"
    );
    let text = format!("{}{}", b.netlist.text(), b.wires);
    let heads: Vec<&str> = text.lines().filter_map(|l| l.split(' ').next()).collect();
    let uniq: BTreeSet<&&str> = heads.iter().collect();
    assert_eq!(uniq.len(), heads.len(), "unique device and source names");
    let t = bc::timing(&px::PICKS[0]);
    let src: Vec<String> = c.sources(&t, 18).into_iter().map(|s| s.0).collect();
    assert_eq!(src.iter().collect::<BTreeSet<_>>().len(), src.len());
    eprintln!(
        "### rot4 block: {} signals, {} FETs, {} sources",
        names.len(),
        b.netlist.transistors(),
        src.len()
    );
}

#[test]
fn gate3_step0_no_null_inputs_and_a_quiet_seam() {
    let t = bc::timing(&px::PICKS[0]);
    let blk = block_chain(18).unwrap();
    let bad = null_shorts(&blk, &t, 18);
    assert!(bad.is_empty(), "{bad:#?}");
    // one wave fewer: the −2 copy's level −1 gates read no wave at the end
    let w = STREAMS.map(|p| p.waves(17));
    let short = rot4([&w[0], &w[1], &w[2], &w[3]]).unwrap();
    let bad = null_shorts(&short, &t, 18);
    assert!(
        !bad.is_empty() && bad.iter().all(|x| x.starts_with("r6_")),
        "{bad:?}"
    );
    let (s0, s1) = (
        segment_chain(0, 1536).unwrap(),
        segment_chain(16, 1536).unwrap(),
    );
    for s in [&s0, &s1] {
        let bad = null_shorts(s, &t, 16);
        assert!(bad.is_empty(), "{bad:#?}");
    }
    let steps = seam_steps(&s0, &s1, &t, 16);
    let worst = steps.iter().map(|x| x.1.abs()).fold(0.0, f64::max);
    let on = steps
        .iter()
        .filter(|x| x.2 > 0.01 * t.vdd)
        .map(|x| x.1.abs())
        .fold(0.0, f64::max);
    eprintln!(
        "### seam seg0 → seg1: {} wires step, worst {:.4} % Vdd, on a live clock {:.2e} % Vdd",
        steps.len(),
        100.0 * worst / t.vdd,
        100.0 * on / t.vdd
    );
    assert!(worst <= 0.005 * t.vdd, "{steps:?}");
    assert!(on <= 1e-9 * t.vdd, "{steps:?}");
}

#[test]
fn gate3_step0_sin_rails_are_the_evens_wave() {
    let t = bc::timing(&px::PICKS[0]);
    let evens: [Even; TICKS] = std::array::from_fn(|p| Even {
        amp: [4e-3 + 1e-3 * p as f64, 2e-3, 1e-3],
        phase: [0.3 * p as f64 - 1.0, 0.7, -2.0],
    });
    let mut worst = 0.0f64;
    for ev in [&NO_EVENS, &evens] {
        let rt = bk::rail_timing(&t, ev).unwrap();
        for ph in 0..TICKS {
            let s = bk::parse_sin(&bk::sin_lines(&t, ev, ph).unwrap(), ph).unwrap();
            assert_eq!(s.at(1.23e-7), sin_sum_at(&t, ev, ph, 1.23e-7));
            for c in [0, 17] {
                for k in 0..8192 {
                    let x = (c as f64 + k as f64 / 8192.0) * t.cycle();
                    worst = worst.max((s.at(x) - rt.hat_at(ph, x)).abs());
                }
            }
        }
    }
    eprintln!("### SIN rails vs Timing::hat_at (Evens): max |err| {worst:.3e} V");
    assert!(worst < 1e-12, "{worst:e}");
    // a turned even term shows
    let mut off = evens;
    off[3].phase[0] += std::f64::consts::PI;
    let rt = bk::rail_timing(&t, &evens).unwrap();
    let turned = (0..512)
        .map(|k| k as f64 * t.cycle() / 512.0)
        .map(|x| (sin_sum_at(&t, &off, 3, x) - rt.hat_at(3, x)).abs())
        .fold(0.0, f64::max);
    assert!(turned > 1e-3, "{turned:e}");
    // the block deck's clock sources become SIN chains
    let w = Pattern::Random.waves(2);
    let body = cr::deck(&px::chain(&w), &pair(), &t, None);
    let d = bk::sin_deck(&body, &t, &evens).unwrap();
    assert!(!d.contains("Vph3 ph3 0 PWL") && d.contains("Vph3 ph3 vs3_8 0\n"));
    assert!(bk::sin_deck("* none\n", &t, &evens).is_err());
}

/// #586's measured single-slice peaks (MSIGaming `VmHWM`, bytes;
/// `bank_cosim_jobs::block_bytes`' table).
const PEAKS_586: [(usize, bool, f64, u64); 16] = [
    (17, true, 40.0, 161_376 * 1024),
    (18, false, 40.0, 60_628_992),
    (18, true, 40.0, 172_986_368),
    (18, false, 80.0, 91_156_480),
    (18, true, 80.0, 204_427_264),
    (18, false, 160.0, 153_653_248),
    (18, true, 160.0, 262_737_920),
    (18, false, 320.0, (256 << 20) + (7 << 20) / 10),
    (18, false, 320.0, 279_396_352),
    (18, false, 320.0, 279_576_576),
    (18, true, 320.0, (330 << 20) + (2 << 20) / 10),
    (18, true, 320.0, 387_014_656),
    (18, false, 640.0, 527_958_016),
    (18, true, 640.0, 635_412_480),
    (18, false, 640.0, 526_708_736),
    (18, true, 640.0, 633_888_768),
];

#[test]
fn gate3_step0_rot_block_bytes_back_test_and_pass1_pin() {
    let (t, w, pr) = (
        bc::timing(&px::PICKS[0]),
        wiring(Quantile::Median).unwrap(),
        pair(),
    );
    let plain = px::chain(&Pattern::Random.waves(17));
    let n1 = cr::vectors(&plain, &t, &plain.build(&pr, Some(&w)).taps).len();
    eprintln!("### plain one-slice kept vectors {n1}");
    assert_eq!(n1, bk::SAVED_REF);
    let bank = Shape::Harmonic(Bank::ideal(9));
    let mut lo_hi = (f64::MAX, 0.0f64);
    for (cy, harm, steps, peak) in PEAKS_586 {
        let shape = if harm { bank } else { Shape::Trapezoid };
        let r = rot_block_bytes((cy, Clocks::Pwl), &shape, Some(steps), n1, 1) as f64 / peak as f64;
        assert!(r > 1.0 && r < 2.0, "{cy} {harm} ramp/{steps}: {r:.3}");
        lo_hi = (lo_hi.0.min(r), lo_hi.1.max(r));
    }
    let rot = block_chain(18).unwrap();
    let all = cr::vectors(&rot, &t, &rot.build(&pr, Some(&w)).taps).len();
    let n4 = recant_spice::bank_block_cal_run::cols(&rot).len();
    eprintln!("### rot4 block-cal kept vectors {n4} (every node's {all})");
    assert_eq!((n4, all), (1 + 16 + 4 * 9 * 2, 834), "4 × 9 stage signals");
    let est = rot_block_bytes((18, Clocks::Sin), &bank, Some(bk::STEPS_PER_RAMP), n4, 4);
    let gib = est as f64 / f64::from(1 << 30);
    eprintln!(
        "### rot_block_bytes: 1 slice ({n1} vectors) {:.3}–{:.3}× #586; 4-way Pass 1 ({n4} vectors, T/8192) {gib:.3} GiB",
        lo_hi.0, lo_hi.1
    );
    assert!(est <= recant_spice::ngspice_budget::MEMORY, "{gib}");
    assert_eq!(est, PASS1_BYTES, "pinned Pass 1 estimate");
}

/// The 4-way Pass 1 estimate on `SIN` clocks, bytes (pinned; Gate 3b
/// Fix 2 dropped the 4 × 117 MiB of PWL knots).
pub(crate) const PASS1_BYTES: u64 = 581_672_532;

/// The committed per-update counters of Gate 2's seed-0 run (read back
/// from `bank-store-symtree-g2` by the cached test): `ph dc c1 s1 … c9 s9`.
pub(crate) const G2_ACCS: &str = include_str!("../data/g2_replay_acc.txt");

pub(crate) fn parse_accs(text: &str) -> Vec<Vec<Acc>> {
    let mut out = vec![Vec::new(); TICKS];
    for l in text.lines().filter(|l| !l.starts_with('#')) {
        let x: Vec<i64> = l.split(' ').map(|v| v.parse().unwrap()).collect();
        let k = x[2..].chunks(2).map(|c| [c[0], c[1]]).collect();
        out[x[0] as usize].push(Acc { dc: x[1], k });
    }
    out
}

#[test]
fn gate3_step0_replay_back_test_and_go_rules() {
    let (d, tau) = design();
    let start = recant_spice::bank_cosim::Drive {
        j: vec![Default::default(); 5],
        dc: 0.0,
    };
    let accs = parse_accs(G2_ACCS);
    let held: Vec<Option<usize>> = accs
        .iter()
        .map(|a| rp::hold(&d, (&LOOP, &LAW), tau, a, &start))
        .collect();
    assert_eq!(held, G2_HELD, "Gate 2's holds from its counters");
    // a plant on its target, and one 0.85 mV off (φ5's Gate 2 offset)
    let rails = |dv: f64| -> Vec<Strobes> { vec![rp::offset(&d, dv, 1024); 8] };
    let on = rp::holds(&d, (&LOOP, &LAW), tau, &rails(0.0), 0);
    let (all, each) = rp::monte_carlo(&d, (&LOOP, &LAW), tau, &rails(0.0), (0..40, BY));
    eprintln!(
        "### on-target open-loop replay: seed 0 {on:?}; 40 seeds 8/8 by {BY} {:.1} %, per rail {each:?}",
        100.0 * all
    );
    // even a plant on its target misses Step 1's replay line open loop:
    // seed 0 holds 7/8 by 1023 and 38.5 % of 200 seeds hold 8/8 (< 98 %;
    // the cached replay test), PIN of the first 40 seeds here
    assert_eq!(held_by(&on, BY), 7, "{on:?}");
    const PIN: f64 = 0.25;
    assert!((all - PIN).abs() < 1e-9 && all < MC_SHARE, "{all}");
    assert_eq!(
        rp::holds(&d, (&LOOP, &LAW), tau, &rails(0.85e-3), 0),
        vec![None; 8]
    );
    // a 16-cycle record tiled: the strobe rotations and the chop repeat
    let seg = rp::offset(&d, 0.1e-3, 16);
    let tiled = rp::tile(&seg, 1024);
    assert_eq!((&tiled[..16], &tiled[1008..]), (&seg[..], &seg[..]));
    assert_eq!(tiled, rp::offset(&d, 0.1e-3, 1024));
    let ok = Step1 {
        dv0: vec![0.01e-3; 8],
        eta: (0.98, 0.99),
        held: vec![Some(511); 8],
        mc: 1.0,
        mc_high: 1.0,
        budget: true,
        logic: [true; 3],
        wall: 1500.0,
    };
    assert!(step1_go(&ok).is_empty());
    let fails = |s: Step1| step1_go(&s).len();
    let dv0 = vec![0.06e-3; 8];
    assert_eq!(fails(Step1 { dv0, ..ok.clone() }), 1);
    let eta = (0.977, 0.99);
    assert_eq!(fails(Step1 { eta, ..ok.clone() }), 1);
    let held = G2_HELD.to_vec();
    assert_eq!(fails(Step1 { held, ..ok.clone() }), 1);
    assert_eq!(
        fails(Step1 {
            mc: 0.97,
            ..ok.clone()
        }),
        1
    );
    let budget = false;
    assert_eq!(
        fails(Step1 {
            budget,
            ..ok.clone()
        }),
        1
    );
    // a logic failure in Pass 1, Pass 2 or seg0 alone is NO-GO
    for i in 0..3 {
        let mut logic = [true; 3];
        logic[i] = false;
        let f = step1_go(&Step1 {
            logic,
            ..ok.clone()
        });
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].starts_with(["Pass 1", "Pass 2", "seg0"][i]), "{f:?}");
    }
    assert_eq!(
        fails(Step1 {
            wall: 1680.0,
            ..ok.clone()
        }),
        0
    );
    assert_eq!(fails(Step1 { wall: 1681.0, ..ok }), 1);
}

/// 256 cycles from `a` to `b` (V), linear.
fn ramp(a: f64, b: f64) -> Vec<f64> {
    (0..256).map(|c| a + (b - a) * c as f64 / 255.0).collect()
}

#[test]
fn gate3_step2_go_rules_every_branch() {
    let (one, mixed) = (vec![1; 8], vec![1, -1, 1, -1, 1, -1, 1, -1]);
    let run = |v: Vec<f64>, dc: Vec<i64>| Step2 {
        dv0: vec![v; 8],
        dc: vec![dc; 8],
        logic: true,
        fails: Vec::new(),
    };
    let go = |s: &Step2| step2_go(s).len();
    // a converging rail from 0.045 mV, its dc counter one-signed: GO
    let healthy = run(ramp(0.045e-3, 0.01e-3), one.clone());
    assert!(step2_go(&healthy).is_empty(), "{:?}", step2_go(&healthy));
    // 1: |late| over 0.15 mV (not diverging, dc mixed)
    assert_eq!(go(&run(vec![0.16e-3; 256], mixed.clone())), 8);
    assert_eq!(go(&run(vec![-0.149e-3; 256], mixed.clone())), 0);
    // 1: |early| > 0.04 mV and |late| beyond |early| + 0.03 mV
    assert_eq!(go(&run(ramp(0.05e-3, 0.095e-3), mixed.clone())), 8);
    // ... not checked from |early| <= 0.04 mV
    assert_eq!(go(&run(ramp(0.03e-3, 0.075e-3), mixed.clone())), 0);
    // 2: a diverging rail with a one-signed dc counter (8/8, 7/8)
    let grow = || ramp(0.02e-3, 0.065e-3);
    assert_eq!(go(&run(grow(), one.clone())), 8);
    assert_eq!(go(&run(grow(), vec![-1, -1, -1, 1, -1, -1, -1, -1])), 8);
    // ... not at 6/8 or with zero counts, nor with the dc mixed
    assert_eq!(go(&run(grow(), vec![1, 1, 1, 1, 1, 1, 0, 0])), 0);
    assert_eq!(go(&run(grow(), vec![1, 1, 1, -1, 1, 1, -1, 1])), 0);
    assert_eq!(go(&run(grow(), mixed)), 0);
    // ... shrinking, or at most 0.05 mV, passes
    assert_eq!(go(&run(ramp(0.12e-3, 0.08e-3), one.clone())), 0);
    assert_eq!(go(&run(vec![0.0499e-3; 256], one.clone())), 0);
    assert_eq!(go(&run(vec![0.051e-3; 256], one)), 8);
    // a negative rail is judged by its magnitude
    let mut neg = healthy.clone();
    neg.dv0[3] = ramp(-0.05e-3, -0.095e-3);
    assert_eq!(step2_go(&neg).len(), 2, "criteria 1 and 2");
    neg.dc[3] = vec![-1, 1, -1, 1, -1, 1, -1, 1];
    assert_eq!(step2_go(&neg).len(), 1, "{:?}", step2_go(&neg));
    // 3: a logic failure, a ledger or integrity failure
    assert_eq!(
        go(&Step2 {
            logic: false,
            ..healthy.clone()
        }),
        1
    );
    let fails = vec!["a run over its estimate".to_string()];
    assert_eq!(go(&Step2 { fails, ..healthy }), 1);
}

#[test]
fn gate3_step0_pass_logic_reads_every_slice() {
    use recant_spice::bank_cosim_rot::covers_slices;
    use recant_spice::lal2_chain_run::{Outcome, Unit};
    let c = block_chain(bk::CYCLES).unwrap();
    let names = cr::unit_names(&c);
    assert_eq!(names.len(), 4 * 9, "4 × 9 stage signals");
    let o = |n: &[String], track: f64| Outcome {
        cycles: bk::CYCLES - 1,
        clocks: Default::default(),
        clamps: Default::default(),
        supply: Default::default(),
        gated: Default::default(),
        extra: Default::default(),
        loads: 0.0,
        start: 0.0,
        points: 0,
        units: n
            .iter()
            .map(|x| {
                (
                    x.clone(),
                    Unit {
                        track,
                        ..Unit::default()
                    },
                )
            })
            .collect(),
        by_cycle: Vec::new(),
    };
    assert!(bcr::pass_logic(&c, &o(&names, 0.0)));
    // a unit out of tolerance fails the pass
    assert!(!bcr::pass_logic(&c, &o(&names, 1.0)));
    // a slice missing, or one unit missing or doubled, fails coverage
    for p in PREFIXES {
        let some: Vec<String> = names
            .iter()
            .filter(|n| !n.starts_with(p))
            .cloned()
            .collect();
        assert!(!covers_slices(&c, &some), "{p}");
        assert!(!bcr::pass_logic(&c, &o(&some, 0.0)), "{p}");
    }
    let mut one = names.clone();
    one.pop();
    assert!(!covers_slices(&c, &one));
    one.push(names[0].clone());
    assert!(!covers_slices(&c, &one));
    assert!(covers_slices(&c, &names));
}
