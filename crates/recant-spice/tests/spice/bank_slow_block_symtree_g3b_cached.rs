//! Issue #774 Gate 3b, Step 0b on MSIGaming's cached stores (no ngspice:
//! every run is refused). Each test verifies the committed frozen SPICE store
//! extract table (or refreshes it locally under `RECANT_G3B_WRITE`), so the
//! Tier 1 and Tier 2 pins (`bank_slow_block_symtree_g3b_pins`) read the
//! offline SPICE stores' recorded numbers with no store on disk.
//!
//! - `gate3b_step0b_cached_old_seg0_table`: Gate 3's `old_seg0` (the
//!   block-cal's plant, its stored segment 0) per rail: `dV0` and `V_L`
//!   over `8 .. 16`, the base harmonic errors over `8 .. 13`.
//! - `gate3b_step0b_cached_gate2_out_of_sample` (Fix 8): Gate 2's 96
//!   stored segments; `I_mis` fitted on cycles `8 .. 256` only at frozen
//!   `C_DC`, analytic `α_k` and `G_DC_G2`; the trajectory's RMSE on
//!   `256 .. 1,536` against the one-way replay's, and the closed-loop
//!   plant table.
//! - `gate3c_cached_legs_check` (Gate 3c Step 0c): the stored Leg A,
//!   Leg B and `old_seg0` all read from the store, Gate 3c's diagnosis
//!   passing on them, and `new_seg0`'s prediction against the tables
//!   pinned on #774 (Gate 3c §3) within 0.0002 mV.
use crate::bank_slow_block_symtree_g3 as g3;
use crate::bank_slow_block_symtree_g3_cached::{GATE2_STORE, gate2_cycles};
use crate::bank_slow_block_symtree_g3_go::{G2_ACCS, G2_HELD, design, parse_accs};
use crate::bank_slow_block_symtree_g3_loop::{G_DC_G2, G2_DV0};
use crate::bank_slow_block_symtree_g3b_pins::{G2_TABLE, OLD_SEG0};
use crate::slow_block_fixtures::{LAW, LOOP, PLAN};
use recant_spice::bank::{Cx, Design, ORDER};
use recant_spice::bank_block_cal_run as bcr;
use recant_spice::bank_cosim_rot::first_segment;
use recant_spice::bank_g3_pass2b::{Reading, delta, readings, v_mean, window};
use recant_spice::bank_g3_replay::{self as rp, RailPlant};
use recant_spice::bank_g3_replay_mc::{C_DC, ODD, alpha};
use recant_spice::clocks::TICKS;
use recant_spice::ngspice::{audit, refuse_runs};
use recant_spice::ngspice_budget::Ledger;
use std::path::Path;

const G2_RMSE: [(f64, f64); TICKS] = [
    (0.003567287534737794, 0.0019376679829541594),
    (0.0001544118278461025, 0.00033378040818233574),
    (9.358760808173999e-5, 0.000298018538211651),
    (9.485189819493219e-5, 0.00034675532277221225),
    (0.00014349238981007606, 0.0004307390835237962),
    (9.170274614294826e-5, 0.0004165468551696425),
    (0.0002484171341097716, 0.0005576415594874783),
    (0.005914041297623668, 0.0013503535966597879),
];

fn rail_line(p: usize, s: &[f64], base: &[Cx; ORDER + 1]) -> String {
    let mut w: Vec<String> = vec![p.to_string()];
    w.extend(s.iter().map(|x| format!("{x:e}")));
    w.extend(
        base[1..]
            .iter()
            .flat_map(|z| [format!("{:e}", z.re), format!("{:e}", z.im)]),
    );
    w.join(" ") + "\n"
}

/// Check the committed table `name` against `text` (written first
/// under `RECANT_G3B_WRITE`).
fn table(name: &str, text: &str) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name);
    if recant_spice::harness_env::g3b_write() {
        std::fs::write(&file, text).unwrap();
    }
    let committed = std::fs::read_to_string(&file).unwrap();
    assert_eq!(committed, text, "committed {name}");
}

/// The mean base harmonic errors `ΔV_k` (`k = 1 ..= 9`) over cycles `w`.
fn base(d: &Design, v: &[Vec<Cx>], w: std::ops::Range<usize>) -> [Cx; ORDER + 1] {
    let n = w.len() as f64;
    std::array::from_fn(|k| match k {
        0 => Cx::default(),
        _ => v[w.clone()]
            .iter()
            .fold(Cx::default(), |a, x| a + delta(d, x, k))
            .scale(1.0 / n),
    })
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads Gate 3's store; no ngspice)"]
fn gate3b_step0b_cached_old_seg0_table() {
    let _refuse = refuse_runs();
    let cx = g3::coupled_ctx();
    let d = &cx.design;
    let fb = g3::ballast(&cx);
    let (_, f, p2) = g3::block_cal(&cx, &fb, &Ledger::default());
    let pre = bcr::plant_rails(&cx, &f, &p2).unwrap();
    let dir = g3::store().join("bank-slow-block-symtree-g3");
    let (s, cached, _) = first_segment(&cx, &pre, &fb, (PLAN, &dir)).unwrap();
    assert!(cached, "old_seg0 not in the store");
    let r = readings(d, &s.cycles, &vec![vec![Cx::default(); 10]; TICKS]);
    let (dv, vl) = (window(&r, 8..16, |x| x.dv0), v_mean(&r, 8..16));
    let mut text = String::from(OLD_SEG0.lines().next().unwrap());
    text.push('\n');
    for p in 0..TICKS {
        let v: Vec<Vec<Cx>> = s.cycles[p].iter().map(|y| y.co.v.clone()).collect();
        text += &rail_line(p, &[dv[p], vl[p]], &base(d, &v, 8..13));
    }
    let m = |f: fn(&Reading) -> f64, c: usize| (0..TICKS).map(|p| f(&r[p][c])).sum::<f64>() / 8.0;
    for c in 0..16 {
        eprintln!(
            "### old_seg0 c {c}: mean dV0 {:+.4} H_odd {:+.4} V_L {:+.4} mV",
            m(|x| x.dv0, c) * 1e3,
            m(|x| x.h_odd, c) * 1e3,
            m(Reading::v_l, c) * 1e3
        );
    }
    table("g3b_old_seg0.txt", &text);
    assert_eq!(audit().0, 0, "an ngspice run was made");
}

/// Gate 2's per-rail series over its 1,536 cycles (Fix 8).
struct G2 {
    dv: Vec<Vec<f64>>,
    h: Vec<Vec<f64>>,
    dc: Vec<Vec<f64>>,
    v: Vec<Vec<Vec<Cx>>>,
}

fn gate2(d: &Design, tau: f64) -> G2 {
    let (strobes, v) = gate2_cycles(Path::new(GATE2_STORE));
    assert_eq!(rp::holds(d, (&LOOP, &LAW), tau, &strobes, 0), G2_HELD);
    let accs = parse_accs(G2_ACCS);
    let dc = accs
        .iter()
        .map(|a| {
            let dr = rp::schedule(d, (&LOOP, &LAW), tau, a, &rp::zero(d)).1;
            (0..1536)
                .map(|c| dr[(c / LOOP.m).min(dr.len() - 1)].dc)
                .collect()
        })
        .collect();
    let h_of = |x: &Vec<Cx>| ODD.iter().map(|k| alpha(*k) * delta(d, x, *k).re).sum();
    G2 {
        dv: v
            .iter()
            .map(|r| r.iter().map(|x| x[0].re - 0.5 * d.pick.vdd).collect())
            .collect(),
        h: v.iter().map(|r| r.iter().map(h_of).collect()).collect(),
        dc,
        v,
    }
}

/// Rail `p`'s trajectory from cycle 8 under the recorded drive with the
/// constant current `imis` (A): `None` before cycle 8.
fn traj(d: &Design, x: &G2, p: usize, imis: f64) -> Vec<Option<f64>> {
    let (g, cf, n) = (G_DC_G2[p], C_DC * d.pick.f, x.dv[p].len());
    let mut out = vec![None; n];
    let mut v = x.dv[p][8];
    out[8] = Some(v);
    for c in 8..n - 1 {
        if g > 0.0 {
            let veq = (imis + x.dc[p][c]) / g - x.h[p][c + 1];
            v = veq + (v - veq) * (-g / cf).exp();
        } else {
            v += (imis + x.dc[p][c]) / cf;
        }
        out[c + 1] = Some(v);
    }
    out
}

fn rmse(a: &[f64], b: &[f64]) -> f64 {
    let s: f64 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
    (s / a.len() as f64).sqrt()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads Gate 2's store; no ngspice)"]
fn gate3b_step0b_cached_gate2_out_of_sample() {
    let _refuse = refuse_runs();
    let (d, tau) = design();
    let x = gate2(&d, tau);
    let (fit, test) = (9..256, 256..1536);
    let mut text = String::from(G2_TABLE.lines().next().unwrap());
    text.push('\n');
    let mut rm = Vec::new();
    for p in 0..TICKS {
        let (t0, t1) = (traj(&d, &x, p, 0.0), traj(&d, &x, p, 1.0));
        let at = |t: &[Option<f64>], c: usize| t[c].unwrap();
        let num: f64 = fit
            .clone()
            .map(|c| (at(&t1, c) - at(&t0, c)) * (x.dv[p][c] - at(&t0, c)))
            .sum();
        let den: f64 = fit.clone().map(|c| (at(&t1, c) - at(&t0, c)).powi(2)).sum();
        let imis = num / den;
        let tn = traj(&d, &x, p, imis);
        let plant = RailPlant::new(&d, tau, G_DC_G2[p]);
        let mut v = 0.0;
        let old: Vec<f64> = (0..1536)
            .map(|c| {
                let b = v;
                v = plant.step(v, x.dc[p][c]);
                G2_DV0[p] + 0.5 * (b + v)
            })
            .collect();
        let act = &x.dv[p][test.clone()];
        let new: Vec<f64> = test.clone().map(|c| at(&tn, c)).collect();
        let (rn, ro) = (rmse(&new, act), rmse(&old[test.clone()], act));
        let g = G_DC_G2[p];
        let hb = x.h[p][8..16].iter().sum::<f64>() / 8.0;
        let dv0 = match g > 0.0 {
            true => imis / g - hb,
            false => x.dv[p][8..16].iter().sum::<f64>() / 8.0,
        };
        eprintln!(
            "### Fix 8 φ{p}: G {:.4} mS, I_mis {:+.2} nA, RMSE new {:.4} old {:.4} mV ({:.2}×), dV0_err {:+.4} mV",
            g * 1e3,
            imis * 1e9,
            rn * 1e3,
            ro * 1e3,
            ro / rn,
            dv0 * 1e3
        );
        rm.push((rn, ro));
        let imis = if g > 0.0 { 0.0 } else { imis };
        text += &rail_line(p, &[g, dv0, imis], &base(&d, &x.v[p], 8..16));
    }
    table("g3b_g2_plant.txt", &text);
    eprintln!("### Fix 8 RMSE (new, old) V: {rm:?}");
    assert_eq!(rm, G2_RMSE, "pinned RMSE");
    for (p, (rn, ro)) in G2_RMSE.iter().copied().enumerate().take(7).skip(1) {
        assert!(ro / rn >= 2.0, "φ{p}: cut {:.2}×", ro / rn);
        assert!(rn <= if p == 6 { 0.28e-3 } else { 0.18e-3 }, "φ{p}: {rn:e}");
    }
    assert_eq!(audit().0, 0, "an ngspice run was made");
}

/// Gate 3c's pinned prediction (#774, §3), mV: per window (`2 .. 4`,
/// `8 .. 13`), `dV0` then `H_odd`, per rail.
const PRED_3C: [[[f64; TICKS]; 2]; 2] = [
    [
        [
            -0.0250, 0.0134, 0.0089, 0.0139, 0.0040, 0.0262, -0.0098, 0.0350,
        ],
        [
            -0.0155, -0.0193, -0.0120, -0.0140, -0.0098, -0.0176, 0.0081, -0.0137,
        ],
    ],
    [
        [
            -0.0678, -0.0366, -0.0485, -0.0287, -0.0506, -0.0270, -0.0728, -0.0347,
        ],
        [
            0.0581, 0.0382, 0.0543, 0.0383, 0.0547, 0.0375, 0.0575, 0.0375,
        ],
    ],
];

/// Gate 3c's pinned leg shares `t_p` (#774, §3).
const T_3C: [f64; TICKS] = [
    0.4519, 0.5483, 0.4447, 0.5486, 0.4479, 0.5326, 0.4649, 0.5378,
];

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads Gate 3's store; no ngspice)"]
fn gate3c_cached_legs_check() {
    let _refuse = refuse_runs();
    let cx = g3::coupled_ctx();
    let ledger = Ledger::default();
    let b = crate::bank_slow_block_symtree_g3b::pass2b(&cx, &ledger);
    assert!(
        b.legs.iter().all(|l| l.1),
        "Leg A and Leg B read from the store"
    );
    let f = recant_spice::bank_g3_pass2b::diagnose(&b.diag);
    eprintln!(
        "### Gate 3c diagnosis on the stored legs: {}",
        if f.is_empty() {
            "GO (8/8)".into()
        } else {
            f.join("; ")
        }
    );
    assert!(f.is_empty(), "Gate 3c's diagnosis fails on the stored legs");
    let old = crate::bank_slow_block_symtree_g3b::old_seg0(&cx, &b);
    let pred = crate::bank_slow_block_symtree_g3b::prediction(&cx, &b, &old);
    let t = recant_spice::bank_g3_pass2b::shares(&b.diag.v_a, &b.v_b);
    crate::bank_slow_block_symtree_g3b::eigen_log(&t, &pred, None);
    let mut worst = 0.0f64;
    for w in 0..2 {
        for i in 0..2 {
            for p in 0..TICKS {
                worst = worst.max((pred[w][i][p] * 1e3 - PRED_3C[w][i][p]).abs());
            }
        }
    }
    let wt = (0..TICKS)
        .map(|p| (t[p] - T_3C[p]).abs())
        .fold(0.0, f64::max);
    eprintln!("### Gate 3c prediction vs #774's tables: worst {worst:.5} mV, t_p worst {wt:.5}");
    assert!(
        worst <= 0.0002,
        "prediction off #774's tables by {worst} mV"
    );
    assert!(wt <= 0.0001, "t_p off by {wt}");
    assert_eq!(audit().0, 0, "an ngspice run was made");
}
