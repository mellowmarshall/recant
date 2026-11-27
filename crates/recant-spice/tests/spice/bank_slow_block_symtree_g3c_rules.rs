//! Issue #774 Gate 3c, Step 0c (no ngspice, no store): every branch of
//! Pass 2b's diagnosis gate (the fitted `G_fast` band, the `C_DC`
//! settling fit, the C1a tail, C1b), the superposition prediction,
//! `new_seg0`'s closure (6a, the zero 6b / 6c, the 32-value eigenvector
//! bar), the calibration and Step 1.5's rule.
use crate::bank_slow_block_symtree_g3_go::design;
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_cosim::{self as bc, Drive};
use recant_spice::bank_g3_pass2b::{self as pb, Closure, DI_STEP, Diag, Pair, Reading};
use recant_spice::bank_g3_replay_mc::{self as mc, Forecast, Share2};
use recant_spice::clocks::TICKS;
use recant_spice::lal2_prefix as px;

fn cycle() -> f64 {
    bc::timing(&px::PICKS[0]).cycle()
}

/// Gate 3c's fitted conductances per rail (0.542 / 0.612 mS), S.
fn g_fit() -> [f64; TICKS] {
    std::array::from_fn(|p| [0.542e-3, 0.612e-3][p % 2])
}

fn diag_ok() -> Diag {
    let (g, c) = (g_fit(), cycle());
    Diag {
        budget: true,
        wall: [1500.0; 2],
        logic: [true; 2],
        v_a: std::array::from_fn(|p| [0.39e-3, 0.44e-3][p % 2]),
        g_fast: g,
        recip_v: g.map(|x| pb::tail(x, c) + 0.002e-3),
        recip_h: [-0.010e-3; TICKS],
        c_dc: [56.5e-12, 54.3e-12],
        cycle: c,
    }
}

fn n_diag(f: &dyn Fn(&mut Diag)) -> usize {
    let mut x = diag_ok();
    f(&mut x);
    pb::diagnose(&x).len()
}

#[test]
fn gate3c_step0c_diagnosis_rule_every_branch() {
    assert!(
        pb::diagnose(&diag_ok()).is_empty(),
        "{:?}",
        pb::diagnose(&diag_ok())
    );
    let n = n_diag;
    assert_eq!(n(&|x| x.budget = false), 1);
    assert_eq!(n(&|x| x.wall[1] = 1681.0), 1);
    assert_eq!(n(&|x| x.wall[0] = 1680.0), 0);
    assert_eq!(n(&|x| x.logic[0] = false), 1);
    assert_eq!(n(&|x| x.v_a[0] = 0.339e-3), 1);
    assert_eq!(n(&|x| x.v_a[3] = 0.491e-3), 1);
    // the fitted band ±10 % of 0.542 / 0.612 mS (a rail off the band is
    // off its parity's spread too); the spread alone at 5 %
    assert_eq!(n(&|x| x.g_fast[4] = 0.597e-3), 2, "even high");
    assert_eq!(n(&|x| x.g_fast[0] = 0.487e-3), 2, "even low");
    assert_eq!(n(&|x| x.g_fast[5] = 0.674e-3), 2, "odd high");
    assert_eq!(n(&|x| x.g_fast[1] = 0.550e-3), 2, "odd low");
    assert_eq!(n(&|x| x.g_fast[2] = 0.565e-3), 0, "4.1 % spread");
    assert_eq!(n(&|x| x.g_fast[2] = 0.572e-3), 1, "5.2 % spread");
    // the old Gate 3b band fails every rail
    let old = |x: &mut Diag| x.g_fast = std::array::from_fn(|p| [0.880e-3, 0.953e-3][p % 2]);
    assert!(n(&old) >= 8);
    // a NaN or negative G_fast: band, spread and C1a's tail
    assert_eq!(n(&|x| x.g_fast[3] = f64::NAN), 3);
    assert!(n(&|x| x.g_fast[0] = -0.542e-3) >= 2);
    // C1a: the step less its RC tail within 0.011 mV
    let tail6 = pb::tail(0.542e-3, cycle());
    assert_eq!(n(&|x| x.recip_v[6] = tail6 + 0.012e-3), 1);
    assert_eq!(n(&|x| x.recip_v[6] = tail6 - 0.0109e-3), 0);
    assert_eq!(n(&|x| x.recip_v[6] = f64::NAN), 1);
    // Gate 3b's measured φ4 (−0.0199 mV at 0.5422 mS) passes C1a
    let m = |x: &mut Diag| (x.g_fast[4], x.recip_v[4]) = (0.5422e-3, -0.0199e-3);
    assert_eq!(n(&m), 0);
    assert_eq!(n(&|x| x.recip_v[4] = -0.0199e-3 - 0.011e-3), 1);
    // C1b unchanged
    assert_eq!(n(&|x| x.recip_h[7] = 0.021e-3), 1);
    assert_eq!(n(&|x| x.recip_h[7] = -0.019e-3), 0);
    // the C_DC fit within 57.03 pF ± 15 %
    assert_eq!(n(&|x| x.c_dc[0] = 48.4e-12), 1);
    assert_eq!(n(&|x| x.c_dc[1] = 65.7e-12), 1);
    assert_eq!(n(&|x| x.c_dc[1] = f64::NAN), 1);
    assert_eq!(n(&|x| x.c_dc = [48.5e-12, 65.6e-12]), 0);
}

#[test]
fn gate3c_step0c_tail_and_netlist_c_dc() {
    let (d, _) = design();
    let cyc = cycle();
    let net = d.c0() + C_REF + d.res.iter().map(|r| r.cm).sum::<f64>();
    assert!((net - pb::C_DC_NET).abs() < 0.0001e-12, "{net:e}");
    // τ = C / (G T); tail = (ΔI/G) τ (1 − e^{−1/τ}) (e^{−4/τ} − e^{−7/τ})
    let g = 0.542e-3;
    let tau = pb::C_DC_NET / (g * cyc);
    let want = (DI_STEP / g)
        * tau
        * (1.0 - (-1.0 / tau).exp())
        * ((-4.0 / tau).exp() - (-7.0 / tau).exp());
    assert_eq!(pb::tail(g, cyc), want);
    assert!(
        pb::tail(g, cyc) < 0.0 && pb::tail(g, cyc) > -0.02e-3,
        "{:e}",
        pb::tail(g, cyc)
    );
    // a stiffer rail settles sooner: less tail
    assert!(pb::tail(2.0 * g, cyc).abs() < pb::tail(g, cyc).abs());
    assert!(pb::tail(g, 0.0).is_nan() && pb::tail(g, f64::NAN).is_nan());
}

/// Readings whose `dV0` is `f(p, c)` and `H_odd` `h(p, c)`.
fn reads(
    f: impl Fn(usize, usize) -> f64,
    h: impl Fn(usize, usize) -> f64,
    cycles: usize,
) -> Vec<Vec<Reading>> {
    (0..TICKS)
        .map(|p| {
            (0..cycles)
                .map(|c| Reading {
                    dv0: f(p, c),
                    h_odd: h(p, c),
                    h_even: 0.0,
                    h_even_p2: 0.0,
                    s_sin: 0.0,
                })
                .collect()
        })
        .collect()
}

#[test]
fn gate3c_step0c_settling_fit_and_c_dc() {
    let (tau, vinf, a) = (1.048, -0.9278e-3, 0.523);
    let y: Vec<f64> = (0..8)
        .map(|c| vinf * (1.0 - a * (-(c as f64) / tau).exp()))
        .collect();
    let (t, v, aa, r) = pb::fit_settle(&y);
    assert!(
        (t - tau).abs() < 1e-9 && (v / vinf - 1.0).abs() < 1e-9 && (aa - a).abs() < 1e-9,
        "{t} {v:e} {aa}"
    );
    assert!(r < 1e-24, "{r:e}");
    // the legs: A flat, B the step on V_L (even rails), split dV0 / H_odd
    let la = reads(|_, _| 0.35e-3, |_, _| 0.07e-3, 8);
    let lb = reads(
        |p, c| 0.35e-3 + 0.8 * if p % 2 == 0 { y[c] } else { 0.0 },
        |p, c| 0.07e-3 + 0.2 * if p % 2 == 0 { y[c] } else { 0.0 },
        8,
    );
    let cyc = cycle();
    let c = pb::c_dc_fit(&la, &lb, cyc);
    let want = tau * (DI_STEP / vinf) * cyc;
    assert!((c[0] / want - 1.0).abs() < 1e-9, "{:e} vs {want:e}", c[0]);
    assert!((56.0e-12..57.0e-12).contains(&c[0]), "56.5 pF: {:e}", c[0]);
    assert!(
        c[1].is_nan() || !(48.5e-12..=65.6e-12).contains(&c[1]),
        "a flat parity has no C_DC"
    );
}

#[test]
fn gate3c_step0c_superposition_prediction() {
    // windows: old/new 2..4 with the legs' 2..4; 8..13 with the legs' 4..8
    let old = reads(
        |p, c| 0.30e-3 + 0.01e-3 * c as f64 + 1e-6 * p as f64,
        |_, c| 0.05e-3 + 0.002e-3 * c as f64,
        16,
    );
    let a = reads(|_, c| 0.33e-3 + 0.003e-3 * c as f64, |_, _| 0.07e-3, 8);
    let b = reads(|_, c| -0.44e-3 - 0.004e-3 * c as f64, |_, _| -0.06e-3, 8);
    let t: [f64; TICKS] = std::array::from_fn(|p| 0.45 + 0.01 * p as f64);
    let pr = pb::predict(&old, (&a, &b), &t);
    let m = |lo: f64, hi: f64| 0.5 * (lo + hi);
    for p in 0..TICKS {
        let (tp, o) = (t[p], 1e-6 * p as f64);
        // 2..4: old c 2, 3; legs c 2, 3
        let d24 = 0.30e-3 + 0.025e-3 + o + tp * ((-0.44e-3 - 0.010e-3) - (0.33e-3 + 0.0075e-3));
        // 8..13: old c 8..12; legs c 4..7
        let d813 = 0.30e-3
            + 0.10e-3
            + o
            + tp * ((-0.44e-3 - m(0.016e-3, 0.028e-3)) - (0.33e-3 + m(0.012e-3, 0.021e-3)));
        assert!((pr[0][0][p] - d24).abs() < 1e-15, "φ{p} dV0 2..4");
        assert!((pr[1][0][p] - d813).abs() < 1e-15, "φ{p} dV0 8..13");
        assert!((pr[0][1][p] - (0.055e-3 + tp * -0.13e-3)).abs() < 1e-15);
        assert!((pr[1][1][p] - (0.07e-3 + tp * -0.13e-3)).abs() < 1e-15);
    }
    assert_eq!(
        pb::shares(&[0.4e-3; TICKS], &[-0.5e-3; TICKS]),
        [0.4 / 0.9; TICKS]
    );
    assert_eq!(pb::measured(&old)[1][0], pb::window(&old, 8..13, |r| r.dv0));
}

fn pair(v: f64) -> Pair {
    [[[v; TICKS]; 2]; 2]
}

fn closure_ok() -> Closure {
    Closure {
        new_8_16: [0.01e-3; TICKS],
        old_8_16: [0.40e-3; TICKS],
        v_a: [0.39e-3; TICKS],
        new_2_4: [0.0; TICKS],
        new_8_13: [0.01e-3; TICKS],
        got: pair(0.03e-3),
        pred: pair(0.03e-3),
        logic: true,
        eta: (0.98, 0.99),
        budget: true,
        wall: 1600.0,
    }
}

#[test]
fn gate3c_step0c_closure_rule_every_branch() {
    assert!(
        pb::closure(&closure_ok()).is_empty(),
        "{:?}",
        pb::closure(&closure_ok())
    );
    let f = |g: &dyn Fn(&mut Closure)| {
        let mut x = closure_ok();
        g(&mut x);
        pb::closure(&x)
    };
    let one = |g: &dyn Fn(&mut Closure), tag: &str| {
        let v = f(g);
        assert!(v.len() == 1 && v[0].starts_with(tag), "{tag}: {v:?}");
    };
    one(&|x| x.new_8_16[3] = 0.041e-3, "6a (linearity only)");
    assert!(f(&|x| x.new_8_16[3] = 0.039e-3).is_empty());
    one(&|x| x.new_8_16[4] = f64::NAN, "6a (linearity only)");
    one(&|x| x.old_8_16[0] = f64::NAN, "6a (linearity only)");
    one(
        &|x| x.new_2_4 = [0.021e-3; TICKS],
        "6b (absolute): |mean V(2..4)|",
    );
    one(&|x| x.new_2_4 = [-0.021e-3; TICKS], "6b (absolute)");
    assert!(f(&|x| x.new_2_4 = [0.019e-3; TICKS]).is_empty());
    // 6b has no per-rail bar: one rail far off, the mean still zero
    assert!(f(&|x| (x.new_2_4[0], x.new_2_4[1]) = (0.05e-3, -0.05e-3)).is_empty());
    one(
        &|x| x.new_8_13 = [0.021e-3; TICKS],
        "6c (absolute): |mean V(8..13)|",
    );
    one(&|x| x.new_8_13[2] = 0.036e-3, "6c (absolute): max");
    one(&|x| x.new_8_13[2] = -0.036e-3, "6c (absolute): max");
    assert!(f(&|x| x.new_8_13[2] = 0.034e-3).is_empty());
    one(&|x| x.got[0][0][5] += 0.016e-3, "eigenvector: φ5 dV0(2..4)");
    one(
        &|x| x.got[1][1][2] -= 0.016e-3,
        "eigenvector: φ2 H_odd(8..13)",
    );
    one(
        &|x| x.pred[1][0][7] = f64::NAN,
        "eigenvector: φ7 dV0(8..13)",
    );
    assert!(f(&|x| x.got[1][0][0] += 0.014e-3).is_empty());
    assert_eq!(f(&|x| x.got = pair(0.06e-3)).len(), 32, "all 32 checks");
    one(&|x| x.logic = false, "new_seg0's logic");
    one(&|x| x.eta = (0.977, 0.99), "η");
    one(&|x| x.eta = (0.98, 0.9864), "η");
    one(&|x| x.budget = false, "new_seg0 outside");
    one(&|x| x.wall = 1681.0, "new_seg0 took");
}

#[test]
fn gate3c_step0c_calibration_math() {
    let p2 = vec![
        Drive {
            j: vec![Cx::new(1e-6, 2e-6); 5],
            dc: 1e-6
        };
        TICKS
    ];
    let g = g_fit();
    let v_a = [0.4e-3; TICKS];
    let v_b: [f64; TICKS] = std::array::from_fn(|p| 0.4e-3 + DI_STEP / g[p]);
    let c = pb::calibrate(&p2, (&v_a, &v_b), &[0.3e-3; TICKS]);
    for p in 0..TICKS {
        assert!((c.g_fast[p] / g[p] - 1.0).abs() < 1e-12);
        assert!((c.di_cal[p] + g[p] * 0.4e-3).abs() < 1e-18);
        assert_eq!(c.exact[p], pb::stepped(&p2[p], c.di_cal[p]));
        assert!((c.raw[p] - (1e-6 - c.g_fast[p] * 0.3e-3)).abs() < 1e-18);
    }
}

#[test]
fn gate3c_step1_5_forecast_rule() {
    let s = |pass: usize, held: usize| Share2 {
        seeds: 1000,
        pass,
        held,
        departed: held - pass,
        each: vec![held; 8],
    };
    let ok = Forecast {
        seed0: 8,
        nominal: s(980, 980),
        a_s: [s(950, 950), s(990, 990)],
        g_high: s(960, 960),
    };
    assert!(mc::forecast_go(&ok).is_empty());
    let n = |f: &dyn Fn(&mut Forecast)| {
        let mut x = ok.clone();
        f(&mut x);
        mc::forecast_go(&x).len()
    };
    assert_eq!(n(&|x| x.seed0 = 7), 1);
    assert_eq!(
        n(&|x| x.nominal = s(979, 990)),
        1,
        "a departure fails a seed"
    );
    assert_eq!(n(&|x| x.a_s[0] = s(900, 949)), 1);
    assert_eq!(n(&|x| x.a_s[1] = s(949, 949)), 1);
    assert_eq!(n(&|x| x.g_high = s(10, 949)), 1);
}
