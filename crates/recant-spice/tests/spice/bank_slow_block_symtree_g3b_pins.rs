//! Issue #774 Gate 3b, Step 0b (no ngspice, no store on disk): the
//! block-cal estimate on `SIN` clocks (Fix 2), the Pass 2b legs' deck
//! audit, the diagnosis and closure rules, Step 1.5's rule, and the
//! two-way replay's **regression pins** (Fable C4/C5) on the committed
//! tables (`tests/data/g3b_*.txt`, checked against the stores by
//! `bank_slow_block_symtree_g3b_cached`).
//!
//! Every count below is a regression pin: the two-way model's output on
//! the committed tables at fixed seeds, measured once, not a forecast.
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_symtree_g3_go::{G2_ACCS, G2_HELD, design, parse_accs};
use recant_meter::Unit;
use recant_spice::bank::{Cx, Design, ORDER};
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_block_cal::{self as bk, Clocks, rot_block_bytes};
use recant_spice::bank_cosim::{self as bc, Drive};
use recant_spice::bank_cosim_rot::STREAMS;
use recant_spice::bank_g3_pass2b::{self as pb, DI_STEP, LEG_STREAMS, delta};
use recant_spice::bank_g3_pass2b_run::{LEG, flat, leg_rails};
use recant_spice::bank_g3_replay as rp;
use recant_spice::bank_g3_replay_mc::{self as mc, Coupling, Rail2, Share2, alpha};
use recant_spice::bank_slow_block_seg::{self as seg, PhaseCycle};
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Bank;
use recant_spice::lal2_chain_rot::null_shorts;
use recant_spice::lal2_prefix as px;

/// Gate 3's `old_seg0` per rail: frozen SPICE store extract recorded from the
/// offline Gate 3 ngspice store (same upstream measurement input category as
/// `tests/data/bank_traces.tsv`; cross-checked against the store by the opt-in
/// `bank_slow_block_symtree_g3b_cached` test).
pub(crate) const OLD_SEG0: &str = include_str!("../data/g3b_old_seg0.txt");

/// Gate 2's Fix 8 closed-loop plant per rail: frozen SPICE store extract from
/// the offline Gate 2 ngspice store (cross-checked by `g3b_cached`).
pub(crate) const G2_TABLE: &str = include_str!("../data/g3b_g2_plant.txt");

/// Fix 8's RMSE `(new, old)` on cycles `256 .. 1,536` per rail, V
/// (pinned by the cached test).
pub(crate) const G2_RMSE: [(f64, f64); TICKS] = [
    (0.003567287534737794, 0.0019376679829541594),
    (0.0001544118278461025, 0.00033378040818233574),
    (9.358760808173999e-5, 0.000298018538211651),
    (9.485189819493219e-5, 0.00034675532277221225),
    (0.00014349238981007606, 0.0004307390835237962),
    (9.170274614294826e-5, 0.0004165468551696425),
    (0.0002484171341097716, 0.0005576415594874783),
    (0.005914041297623668, 0.0013503535966597879),
];

/// A leg's kept nodes and meters (checked by `gate3b_precheck`).
pub(crate) const KEPT: usize = 2697;

/// `old_seg0`'s switching part per rail, V (#774 forensics C1,
/// `vectors.json` `C1_sw_seg0`): the rail error after a DC calibration.
pub(crate) const SW_SEG0: [f64; TICKS] = [
    -0.008504830131e-3,
    -0.021122243396e-3,
    -0.019370649124e-3,
    -0.024329184283e-3,
    -0.045302593792e-3,
    -0.049283494248e-3,
    -0.046992791254e-3,
    -0.050265239604e-3,
];

/// Block-cal Pass 1's measured peak (#774 Step 1, `VmHWM`), bytes.
pub(crate) const PASS_PEAK: u64 = (4805 << 20) / 10;

/// A table line: rail `p`, the scalars `s`, the harmonics `1 ..= 9`.
pub(crate) fn rail_line(p: usize, s: &[f64], base: &[Cx; ORDER + 1]) -> String {
    let mut w: Vec<String> = vec![p.to_string()];
    w.extend(s.iter().map(|x| format!("{x:e}")));
    w.extend(
        base[1..]
            .iter()
            .flat_map(|z| [format!("{:e}", z.re), format!("{:e}", z.im)]),
    );
    w.join(" ") + "\n"
}

/// A table's rails: their scalars and harmonics.
pub(crate) fn parse_table(text: &str) -> Vec<(Vec<f64>, [Cx; ORDER + 1])> {
    let rows = text.lines().filter(|l| !l.starts_with('#'));
    let out: Vec<_> = rows
        .map(|l| {
            let x: Vec<f64> = l.split(' ').skip(1).map(|v| v.parse().unwrap()).collect();
            let n = x.len() - 2 * ORDER;
            let mut b = [Cx::default(); ORDER + 1];
            for k in 1..=ORDER {
                b[k] = Cx::new(x[n + 2 * k - 2], x[n + 2 * k - 1]);
            }
            (x[..n].to_vec(), b)
        })
        .collect();
    assert_eq!(out.len(), TICKS, "a table of every rail");
    out
}

/// Step 1.5's rails from a segment's `cycles`: `G_fast` `g`, the base
/// harmonic errors over `8 .. 13` and each rail's resting error from its
/// `V_L` residual `v_res` (V), `v_res − sub H_odd` over the same cycles
/// ([`mc::resting`]; Step 1.5 passes `sub = 1`, the measured resting
/// error, and its `α_s` scales only the dynamic response).
pub(crate) fn forecast_rails(
    d: &Design,
    cycles: &[Vec<PhaseCycle>],
    (g, v_res): (&[f64; 8], &[f64; 8]),
    sub: f64,
) -> Vec<Rail2> {
    (0..TICKS)
        .map(|p| {
            let base = std::array::from_fn(|k| match k {
                0 => Cx::default(),
                _ => cycles[p][8..13]
                    .iter()
                    .fold(Cx::default(), |a, y| a + delta(d, &y.co.v, k))
                    .scale(0.2),
            });
            Rail2 {
                g: g[p],
                dv0: mc::resting(v_res[p], sub, &base),
                imis: 0.0,
                ires: [0.0; 5],
                base,
            }
        })
        .collect()
}

/// Gate 3's conductance per rail at `scale`, S.
fn g3(scale: f64) -> [f64; TICKS] {
    std::array::from_fn(|p| scale * [0.880e-3, 0.953e-3][p % 2])
}

/// Gate 3's rails on `old_seg0`'s base at `g`: each rail's error from
/// `dv0`, its surplus from `ires`.
fn g3_rails(
    g: &[f64; TICKS],
    dv0: impl Fn(usize, &[Cx; ORDER + 1]) -> f64,
    ires: impl Fn(usize) -> [f64; 5],
) -> Vec<Rail2> {
    let t = parse_table(OLD_SEG0);
    (0..TICKS)
        .map(|p| Rail2 {
            g: g[p],
            dv0: dv0(p, &t[p].1),
            imis: 0.0,
            ires: ires(p),
            base: t[p].1,
        })
        .collect()
}

fn coupling(sigma: f64, noise: f64) -> Coupling {
    Coupling {
        c_dc: mc::C_DC,
        a_s: 1.0,
        sigma,
        two_way: true,
        noise,
    }
}

/// Over `seeds` seeds of 1,536 cycles, judged by `by`, charged as one
/// `Sweep` per rail replay.
fn run(rails: &[Rail2], cp: &Coupling, (seeds, by): (u64, usize)) -> Share2 {
    let (d, tau) = design();
    recant_meter::charge(Unit::Sweep, seeds * rails.len() as u64);
    mc::share2(&d, (&LOOP, &LAW), tau, (rails, cp), (0..seeds, by, 1536), 4)
}

#[test]
fn gate3b_step0b_rot_block_bytes_sin_drops_the_phantom_knots() {
    let bank = Shape::Harmonic(Bank::ideal(9));
    let n4 = 1 + 16 + 4 * 9 * 2;
    let est = |c| rot_block_bytes((18, c), &bank, Some(bk::STEPS_PER_RAMP), n4, 4);
    let (pwl, sin) = (est(Clocks::Pwl), est(Clocks::Sin));
    let mib = |x: u64| x as f64 / f64::from(1 << 20);
    let knots = recant_spice::bank_cosim_jobs::block_bytes(18, &bank, None)
        - recant_spice::bank_cosim_jobs::block_bytes(18, &Shape::Trapezoid, None);
    let r = PASS_PEAK as f64 / sin as f64;
    eprintln!(
        "### rot_block_bytes Pass 1/2: PWL {:.1} MiB, SIN {:.1} MiB (knots 4 × {:.1} MiB); measured 480.5 MiB = {:.1} %",
        mib(pwl),
        mib(sin),
        mib(knots),
        100.0 * r
    );
    assert_eq!(pwl - sin, 4 * knots, "4 × 117 MiB of PWL knots");
    assert!((mib(knots) - 117.0).abs() < 0.01, "{}", mib(knots));
    assert!((mib(sin) - 555.0).abs() < 1.0, "~555 MiB: {}", mib(sin));
    assert!((0.5..=1.0).contains(&r) && (r - 0.866).abs() < 5e-4, "{r}");
    assert_eq!(sin, crate::bank_slow_block_symtree_g3_go::PASS1_BYTES);
    // a plain PWL slice is the estimate it was (the #586 back-test)
    let one = |c| rot_block_bytes((18, c), &bank, Some(40.0), bk::SAVED_REF, 1);
    assert_eq!(
        one(Clocks::Pwl),
        recant_spice::bank_cosim_jobs::block_bytes(18, &bank, Some(40.0))
    );
}

#[test]
fn gate3b_step0b_leg_deck_audit() {
    let t = bc::timing(&px::PICKS[0]);
    let chain = LEG.chain(0, 2048).unwrap();
    let bad = null_shorts(&chain, &t, LEG.cycles);
    assert!(bad.is_empty() && LEG.cycles == 8, "{bad:#?}");
    // the seeds: disjoint from Gate 3's streams and their data
    for (a, b) in LEG_STREAMS.iter().zip(STREAMS) {
        assert!(!STREAMS.contains(a), "{a:?}");
        assert_ne!(a.waves(10), b.waves(10));
    }
    // the ballast held at 255: no toggle over the leg, where the plan has
    let st = recant_spice::bank_trace::Stage::of_data().unwrap();
    let nmos = crate::bank_slow_block_symtree_g3_go::pair().nmos;
    let fb = FinBallast::new(&bb::trace(), 2048, &st, (&nmos, 0.70)).unwrap();
    let fl = flat(&fb).unwrap();
    assert!((0..=8).all(|c| fl.code(c) == 255 && fl.toggles(c) == 0));
    assert!(
        (0..=8).any(|c| fb.toggles(c) > 0),
        "the plan's own codes move"
    );
    // Leg B's step: −500 nA on DC, 2 α_k (−500 nA) on each odd harmonic
    let (d, _) = design();
    let rails = vec![recant_spice::bank_cosim_coupled::Banked {
        ph: 0,
        split: bc::Split::new(&d, Cx::new(0.0, 1e-6), 1e-11),
        drive: Drive {
            j: vec![Cx::new(1e-6, -2e-6); 5],
            dc: 3e-7,
        },
        control: None,
        even: None,
    }];
    let (a, b) = (leg_rails(&rails, 0.0), leg_rails(&rails, DI_STEP));
    assert_eq!(
        (a[0].drive.dc, &a[0].drive.j),
        (rails[0].drive.dc, &rails[0].drive.j)
    );
    assert_eq!(b[0].drive.dc, 3e-7 - 500e-9);
    let h = std::f64::consts::FRAC_1_SQRT_2 * 1e-6;
    for (q, want) in [h, -h, -h, h, h].iter().enumerate() {
        let dj = b[0].drive.j[q] - a[0].drive.j[q];
        assert!(
            (dj.re - want).abs() < 1e-18 && dj.im == 0.0,
            "k {}: {dj:?}",
            2 * q + 1
        );
        assert_eq!(
            pb::step_j(DI_STEP)[q],
            Cx::new(2.0 * alpha(2 * q + 1) * DI_STEP, 0.0)
        );
    }
    // the estimate of a leg: half seg0's, within the 6 GiB budget
    let traps = d.res.len() - d.bank.harmonics().count();
    let gib = |c| seg::bytes((8, c, traps), (KEPT, bc::STEPS)) as f64 / f64::from(1 << 30);
    eprintln!(
        "### leg estimate {:.4} GiB (seg0 {:.4} GiB), {KEPT} kept",
        gib(8),
        gib(16)
    );
    assert!(
        (gib(8) - 2.776).abs() < 0.001 && gib(8) <= 6.0,
        "{}",
        gib(8)
    );
}

/// Fix 8's 200-seed closed-loop pins: seeds with 8/8 held by 1,535 and
/// per rail its seeds (regression pins).
const G2_PINS: (usize, [usize; TICKS]) = (0, [200, 200, 155, 146, 0, 26, 200, 200]);

#[test]
fn gate3b_step0b_open_loop_g2_parity() {
    let (d, tau) = design();
    let start = rp::zero(&d);
    let open: Vec<_> = parse_accs(G2_ACCS)
        .iter()
        .map(|a| rp::hold(&d, (&LOOP, &LAW), tau, a, &start))
        .collect();
    assert_eq!(open, G2_HELD, "open-loop parity on the committed counters");
}

#[test]
#[ignore = "tier2"]
fn tier2_gate3b_step0b_fix8_gate2_closed_loop_pins() {
    let _budget = recant_meter_budgets::budget!();
    let rails: Vec<Rail2> = parse_table(G2_TABLE)
        .into_iter()
        .map(|(x, base)| Rail2 {
            g: x[0],
            dv0: x[1],
            imis: x[2],
            ires: [0.0; 5],
            base,
        })
        .collect();
    let s = run(&rails, &coupling(0.0, 0.0), (200, 1535));
    let pct: Vec<f64> = (0..TICKS).map(|p| 100.0 * s.each_share(p)).collect();
    let agree = (0..TICKS)
        .filter(|p| (s.each_share(*p) >= 0.5) == G2_HELD[*p].is_some())
        .count();
    eprintln!(
        "### Fix 8 Gate 2 two-way, 200 seeds by 1535: 8/8 {} seeds, per rail % {pct:?}, {agree}/8 as Gate 2",
        s.held
    );
    assert_eq!(
        (s.held, <[usize; 8]>::try_from(s.each.clone()).unwrap()),
        G2_PINS,
        "pinned"
    );
    assert_eq!(s.held, 0, "Gate 2 held no 8/8");
    assert!(agree >= 7, "{agree}/8");
    assert!(s.each_share(3) >= 0.5, "φ3");
    assert!(s.each_share(4) < 0.15 && s.each_share(5) < 0.15, "φ4/φ5");
    assert!(
        [0, 1, 6, 7].iter().all(|p| s.each_share(*p) >= 0.9),
        "φ0/1/6/7"
    );
}

/// The falsifiability pins: a resting error `dV0_err` (V, [`Rail2::dv0`]
/// as it is) on every rail, and its seeds of 1,000 passing (8/8 by 1,023,
/// no departure). The `<= 85 %` (+0.20 mV) and `<= 5 %` (+0.398 mV)
/// regression bars hold on this reading (996 / 980 / 772 / 17). On the
/// `V_L` reading ([`FALSIFY_V_L`]: 1000 / 1000 / 964 / 505) both +0.20 mV
/// (96.4 %) and +0.398 mV (50.5 %) still fail Step 1.5's 98 % GO bar.
const FALSIFY: [(f64, usize); 4] = [(0.0, 996), (0.05e-3, 980), (0.20e-3, 772), (0.398e-3, 17)];

#[test]
#[ignore = "tier2"]
fn tier2_gate3b_falsifiability_pins() {
    let _budget = recant_meter_budgets::budget!();
    let cp = coupling(mc::sigma_of_fwhm(10.0), 0.0);
    let mut got = Vec::new();
    for (dv, _) in FALSIFY {
        let s = run(
            &g3_rails(&g3(1.0), |_, _| dv, |_| [0.0; 5]),
            &cp,
            (1000, 1023),
        );
        eprintln!(
            "### falsifiability {:+.3} mV: {} of 1000 pass ({} departed)",
            dv * 1e3,
            s.pass,
            s.departed
        );
        got.push((dv, s.pass));
    }
    assert_eq!(got, FALSIFY, "pinned");
    let [z, a, b, c] = FALSIFY.map(|x| x.1);
    assert!(z >= 980 && a >= 950 && b <= 850 && c <= 50, "{FALSIFY:?}");
}

/// The same pins from a `V_L` residual (V): each rail's resting error is
/// [`mc::resting`] of it at `α_s = 1` (the function Step 1.5 calls), so
/// it sits `H_odd` of `old_seg0`'s base (about 0.12 mV) lower.
const FALSIFY_V_L: [(f64, usize); 4] = [
    (0.0, 1000),
    (0.05e-3, 1000),
    (0.20e-3, 964),
    (0.398e-3, 505),
];

#[test]
#[ignore = "tier2"]
fn tier2_gate3b_falsifiability_v_l_pins() {
    let _budget = recant_meter_budgets::budget!();
    let cp = coupling(mc::sigma_of_fwhm(10.0), 0.0);
    let mut got = Vec::new();
    for (v, _) in FALSIFY_V_L {
        let rails = g3_rails(&g3(1.0), |_, b| mc::resting(v, 1.0, b), |_| [0.0; 5]);
        let s = run(&rails, &cp, (1000, 1023));
        eprintln!(
            "### V_L residual {:+.3} mV: {} of 1000 pass ({} departed)",
            v * 1e3,
            s.pass,
            s.departed
        );
        got.push((v, s.pass));
    }
    assert_eq!(got, FALSIFY_V_L, "pinned");
    // 0 and +0.05 mV pass; +0.20 and +0.398 mV fail Step 1.5's 98 % bar
    let [z, a, b, c] = FALSIFY_V_L.map(|x| x.1);
    assert!(
        z >= 980 && a >= 950 && b < 980 && c < 980,
        "{FALSIFY_V_L:?}"
    );
}

/// The 1.5× `G` pins (resting errors `SW_SEG0` as they are): seeds of
/// 1,000 passing with the calibration's harmonic share `2 α_k ΔI_cal`
/// in the drive, and with DC only.
const COUPLED: (usize, usize) = (999, 0);

#[test]
#[ignore = "tier2"]
fn tier2_gate3b_coupled_vs_dc_only_pins() {
    let _budget = recant_meter_budgets::budget!();
    let sigma = mc::sigma_of_fwhm(10.0);
    let (g, t) = (g3(1.5), parse_table(OLD_SEG0));
    let one = |coupled| {
        let ires = |p: usize| mc::surplus(-g[p] * t[p].0[0], (1.0, sigma), coupled);
        run(
            &g3_rails(&g, |p, _| SW_SEG0[p], ires),
            &coupling(sigma, 10e-6),
            (1000, 1023),
        )
        .pass
    };
    let got = (one(true), one(false));
    eprintln!(
        "### 1.5× G, 1000 seeds: coupled 2α_k {} pass, DC-only {}",
        got.0, got.1
    );
    assert_eq!(got, COUPLED, "pinned");
    assert!(got.0 >= 980 && got.1 < 100, "{got:?}");
}
