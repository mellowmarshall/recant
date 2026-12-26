//! Issue #774 Gate 3c, Law (b) (no ngspice): the parity-mode controller's
//! arithmetic against Fable's golden first update (S7), its projection,
//! `HARM` from the law's steps (S5), the dead-banded hold (S4), the
//! 8-cycle common steps, the run's plan, and S8: the 16-cycle leg is the
//! segment chain and the 8-cycle leg is its first 8 cycles.
use crate::bank_slow_block_symtree_g2_rule::{Outcome, held_by, verdict};
use crate::bank_slow_block_symtree_g3_go::{ETA_STEP1, design};
use crate::slow_block_fixtures::{LAW, LOOP};
use recant_spice::bank::Cx;
use recant_spice::bank_cosim as bc;
use recant_spice::bank_cosim_rot::{LEG_8, Leg, STREAMS, segment_chain};
use recant_spice::bank_settle::{GUARDED_070, Stepper, WEIGHTS_070, guarded_for};
use recant_spice::bank_slow::Acc;
use recant_spice::bank_slow_block as sb;
use recant_spice::bank_slow_parity::{self as sp, Law, NPL, ParityCtl, Row};
use recant_spice::bank_slow_parity_run::{plan, sub_step};
use recant_spice::lal2_chain_rot::{null_shorts, seam_steps};

/// Seed 0's counters at `c = 31` (Fable's golden vector).
pub(crate) const GOLDEN: [[i64; 11]; 8] = [
    [24, 8, 12, -12, -8, 0, -8, 16, -8, 20, 8],
    [36, -4, 24, -8, 12, 12, 12, 0, 0, -16, 12],
    [6, 10, 18, -22, 6, 14, 14, -2, -2, 10, -14],
    [16, -16, 28, -12, -4, -16, 0, -8, -8, 28, 0],
    [-20, -8, -4, -8, -24, 12, -20, 0, 16, -4, -32],
    [10, 6, -14, -26, 6, 26, -14, -14, -10, -2, 18],
    [32, -4, 12, -4, 4, 16, 12, 0, 8, -12, -8],
    [26, 2, 34, -14, -10, 22, 10, -6, -2, -14, -18],
];

/// The drives after it (`c = 32 .. 39`), `d0` and steps.
const GOLDEN_A: [Row; 8] = [
    [
        1.123449, 0.069350, 0.0, -0.160582, 0.0, -0.091506, 0.0, 0.032815, 0.0, 0.333439, 0.0,
    ],
    [
        2.645943, 0.256078, -0.625, -0.408724, 0.0, -0.239603, 0.0, 0.118394, 0.0, 0.065718, 0.0,
    ],
    [
        1.360538, 0.021758, -0.15625, -0.642740, 0.0, -0.094653, 0.0, 0.012159, 0.0, 0.014352, 0.0,
    ],
    [
        2.469727, 0.120887, -0.9375, -0.342624, 0.0, -0.192961, 0.0, 0.058147, 0.0, 0.977947, 0.0,
    ],
    [
        0.310412, 0.030042, 0.0, -0.047950, 0.625, -0.028109, 0.3125, 0.013890, 0.0, 0.007710, 1.25,
    ],
    [
        2.267161, 0.180806, 0.0, -1.118755, 0.0, 0.585977, 0.0, 0.084331, 0.0, 0.049481, -0.15625,
    ],
    [
        1.808498, 0.175029, 0.0, -0.279363, 0.0, -0.163769, 0.0, 0.080922, 0.0, 0.044918, 0.0,
    ],
    [
        2.476909, 0.326468, -1.40625, -0.411163, 0.0, 0.221921, 0.0, 0.149281, 0.0, 0.076862,
        0.15625,
    ],
];

/// The DC drives after it, nA (T1).
pub(crate) const GOLDEN_DC_NA: [f64; 8] = [
    5.4561, 12.8503, 6.6076, 11.9945, 1.5075, 11.0107, 8.7832, 12.0294,
];

/// The golden `uC` (T1).
pub(crate) const GOLDEN_UC: [f64; 2] = [1.135094, 2.378292];

pub(crate) fn acc_of(r: &[i64; 11]) -> Acc {
    Acc {
        dc: r[0],
        k: (0..5).map(|k| [r[1 + 2 * k], r[2 + 2 * k]]).collect(),
    }
}

/// The law's steps on the pick's design and the parity terms from them.
pub(crate) fn steps_and_law() -> ((f64, Vec<Cx>), Law) {
    let (d, tau) = design();
    let st = LAW.steps(&LOOP, &d, tau, &sb::BLOCK);
    let law = Law::new(st.0, &st.1).unwrap();
    (st, law)
}

fn close(a: f64, b: f64, tol: f64, what: &str) {
    assert!((a - b).abs() <= tol, "{what}: {a} vs {b} (tol {tol:e})");
}

#[test]
fn bank_slow_parity_harm_from_the_law_steps() {
    // S5: HARM_k = 2 α_k d0 / |dh_k| from LAW.steps, never hard-coded
    let ((d0, dh), law) = steps_and_law();
    let want = [
        -0.09678147,
        0.15447214,
        0.09055501,
        -0.04474564,
        -0.02483713,
    ];
    eprintln!(
        "### d0 {:.6} nA, |dh| nA {:?}, HARM {:?}, G_H {:.9} µV/cyc/d0, dC {:.11e}",
        d0 * 1e9,
        dh.iter().map(|x| x.abs() * 1e9).collect::<Vec<_>>(),
        law.harm,
        law.g_h * 1e3,
        law.dc
    );
    // the repo's steps give d0 = 4.856615 nA; Fable's table used d0
    // rounded to 4.8566 nA, so every term is ~3.1 ppm off: within 5 ppm
    // here, and to its printed digits with the rounded d0
    let rel = |a: f64, b: f64| (a / b - 1.0).abs();
    for k in 0..5 {
        assert!(
            rel(law.harm[k], want[k]) < 5e-6,
            "HARM[{k}] {}",
            law.harm[k]
        );
    }
    assert!(rel(law.g_h, 5.734835e-3) < 5e-6 && rel(law.dc, 6.59171821e-3) < 5e-6);
    let fable = Law::new(4.8566e-9, &dh).unwrap();
    for k in 0..5 {
        close(
            fable.harm[k],
            want[k],
            5e-9,
            &format!("HARM[{k}] at 4.8566 nA"),
        );
    }
    close(fable.g_h, 5.734835e-3, 5e-10, "G_H at 4.8566 nA");
    close(fable.dc, 6.59171821e-3, 5e-11, "dC at 4.8566 nA");
    // the differential steps' implied mode gains read back
    let s = sp::stat();
    for (p, q) in [(0, 0), (0, 1), (1, 0), (1, 2)] {
        close(
            sp::KD / (sp::MNORM[q] * sp::CPM * s[p][q]),
            sp::DD[p][q],
            1e-15,
            "DD",
        );
    }
    assert_eq!(s[0][1], s[0][2]);
    assert!(Law::new(d0, &dh[..4]).is_err() && Law::new(0.0, &dh).is_err());
    assert!(Law::new(d0, &[Cx::new(f64::INFINITY, 0.0); 5]).is_err());
}

#[test]
fn bank_slow_parity_law_rejects_infinite_d0() {
    let ((_, dh), _) = steps_and_law();
    assert!(Law::new(f64::INFINITY, &dh).is_err());
}

#[test]
fn bank_slow_parity_law_rejects_nan_d0() {
    let ((_, dh), _) = steps_and_law();
    assert!(Law::new(f64::NAN, &dh).is_err());
}

#[test]
fn bank_slow_parity_law_rejects_nonfinite_g_h() {
    let err = Law::new(1e10, &[Cx::new(1e-308, 0.0); 5]).unwrap_err();
    assert!(err.contains("G_H"), "{err}");
}

#[test]
fn bank_slow_parity_golden_first_update() {
    let ((d0, _), law) = steps_and_law();
    let mut ctl = ParityCtl::new(law);
    let rows: [Row; 8] = std::array::from_fn(|p| sp::row(&acc_of(&GOLDEN[p])));
    let sums = [0, 1].map(|q| (0..4).map(|j| GOLDEN[q + 2 * j][0]).sum::<i64>());
    assert_eq!(sums, [42, 88], "parity Acc_dc sums");
    ctl.window(&rows, 0, None);
    for q in 0..2 {
        close(ctl.uc[q], GOLDEN_UC[q], 1e-5, "uC");
        close(ctl.ic[q], [0.027685, 0.058007][q], 1e-6, "IC");
    }
    let id = [
        [-0.454892, 0.369790, -0.218512],
        [0.042240, 0.225411, -0.086697],
    ];
    for (q, m) in (0..2).flat_map(|q| (0..3).map(move |m| (q, m))) {
        close(ctl.id[q][m], id[q][m], 1e-6, "ID");
    }
    assert_eq!(ctl.snap, [0.0; 8]);
    let a = ctl.drive();
    for p in 0..8 {
        for i in 0..11 {
            close(a[p][i], GOLDEN_A[p][i], 1e-5, &format!("φ{p} a[{i}]"));
        }
        close(
            a[p][0] * d0 * 1e9,
            GOLDEN_DC_NA[p],
            1e-3,
            &format!("φ{p} DC nA"),
        );
    }
    // a scale of 1 on every harmonic is no scale
    let mut one = ParityCtl::new(law);
    one.window(&rows, 0, Some(&[[1.0; 5]; 8]));
    assert_eq!(one, ctl);
}

#[test]
fn bank_slow_parity_projection_and_steps() {
    for cs0 in [
        [0.0, 0.0, 0.0, 0.0, 0.125],
        [0.3, -0.2, 0.1, 0.05, -0.4],
        NPL,
    ] {
        let mut cs = cs0;
        sp::project(&mut cs);
        let dot: f64 = cs.iter().zip(NPL).map(|(x, n)| x * n).sum();
        assert!(dot.abs() < 1e-12, "{cs0:?}: {dot:e}");
        // idempotent
        let mut again = cs;
        sp::project(&mut again);
        assert!(again.iter().zip(cs).all(|(a, b)| (a - b).abs() < 1e-15));
    }
    assert_eq!(
        [16.0, -16.0, 20.0, -24.0, 0.0].map(sp::step),
        [0.0, 0.0, 0.125, -0.25, 0.0]
    );
    assert_eq!(sp::HP / 16.0, 1.0 / 32.0);
}

#[test]
fn bank_slow_parity_hold_dead_band() {
    // S4: counters inside ±32 read as zero, the Stepper is the pick's
    let (d, _) = design();
    let a = acc_of(&[33, 32, -32, -33, 0, 40, -1, 31, 64, -64, 2]);
    let h = sp::hold_acc(&a);
    assert_eq!(
        (h.dc, h.k.clone()),
        (33, vec![[0, 0], [-33, 0], [40, 0], [0, 64], [-64, 0]])
    );
    let mut st = Stepper::new(guarded_for(&d));
    // quiet counters: the hold engages once its 16-update window fills
    let quiet = acc_of(&[20; 11]);
    for u in 0..GUARDED_070.window - 1 {
        assert_eq!(
            sp::hold_scale(&mut st, 32 * u + 31, &quiet),
            [1.0; 5],
            "update {u}"
        );
    }
    let n = 32 * (GUARDED_070.window - 1) + 31;
    let held = sp::hold_scale(&mut st, n, &quiet);
    let want = WEIGHTS_070.map(|w| GUARDED_070.scale * w);
    assert_eq!((held, st.held), (want, Some(n)));
    // the same counters without the dead band never hold
    let loud = acc_of(&[40; 11]);
    let mut st = Stepper::new(guarded_for(&d));
    for u in 0..2 * GUARDED_070.window {
        assert_eq!(sp::hold_scale(&mut st, 32 * u + 31, &loud), [1.0; 5]);
    }
    assert_eq!(st.held, None);
    // the scale reaches the harmonic steps only
    let ((d0, _), law) = steps_and_law();
    let rows: [Row; 8] = std::array::from_fn(|p| sp::row(&acc_of(&GOLDEN[p])));
    let (mut x, mut y) = (ParityCtl::new(law), ParityCtl::new(law));
    x.window(&rows, 0, None);
    y.window(&rows, 0, Some(&[[0.0; 5]; 8]));
    assert_eq!((x.uc, x.ic, x.id), (y.uc, y.ic, y.id));
    assert!(y.ah.iter().flatten().all(|v| *v == 0.0) && d0 > 0.0);
}

#[test]
fn bank_slow_parity_common_steps_telescope_over_a_window() {
    // window 0 (no common step), then window 1's three common steps at
    // c = 39, 47, 55 and its window at 63: the four intervals' counts sum
    // to the window's, so the integral moves by IC · R · dC · S
    let (_, law) = steps_and_law();
    let mut ctl = ParityCtl::new(law);
    let rows0: [Row; 8] = std::array::from_fn(|p| sp::row(&acc_of(&GOLDEN[p])));
    ctl.window(&rows0, 0, None);
    let ic0 = ctl.ic;
    let total: [f64; 8] = [12.0, -40.0, 8.0, 30.0, -6.0, 22.0, 18.0, -14.0];
    let mut run = [0.0; 8];
    let mut e_sum = [0.0; 2];
    for i in 1..=4 {
        let next: [f64; 8] = std::array::from_fn(|p| (total[p] * i as f64 / 4.0).round());
        let delta: [f64; 8] = std::array::from_fn(|p| next[p] - run[p]);
        let e = [0, 1].map(|q| (0..4).map(|j| delta[q + 2 * j]).sum::<f64>() * 16.0 * law.dc);
        let before = ctl.ic;
        if i < 4 {
            ctl.sub_window(&next);
            assert_eq!(ctl.snap, next);
        } else {
            let mut rows = rows0;
            for p in 0..8 {
                rows[p][0] = next[p];
            }
            ctl.window(&rows, 1, None);
            assert_eq!(ctl.snap, [0.0; 8]);
        }
        for q in 0..2 {
            close(
                ctl.ic[q] - before[q],
                sp::IC * e[q] / sp::R,
                1e-15,
                "ic step",
            );
            close(ctl.uc[q], ctl.ic[q] + e[q], 1e-15, "uc");
            e_sum[q] += e[q];
        }
        run = next;
    }
    for q in 0..2 {
        let s: f64 = (0..4).map(|j| total[q + 2 * j]).sum();
        close(e_sum[q], sp::R * sp::R * law.dc * s, 1e-12, "Σ e");
        close(
            ctl.ic[q] - ic0[q],
            sp::IC * sp::R * law.dc * s,
            1e-12,
            "Δic",
        );
    }
}

#[test]
fn bank_slow_parity_plan_and_steps() {
    let want = [(0, 16), (16, 16), (32, 8), (40, 8), (48, 8), (56, 8)];
    assert_eq!(plan(64).unwrap(), want);
    assert_eq!(plan(256).unwrap().len(), 2 + 28);
    assert!(plan(48).is_err() && plan(0).is_err());
    let subs: Vec<usize> = (0..96).filter(|c| sub_step(*c)).collect();
    assert_eq!(subs, [39, 47, 55, 71, 79, 87]);
    assert_eq!(
        LEG_8,
        Leg {
            streams: STREAMS,
            cycles: 8
        }
    );
}

#[test]
fn bank_slow_parity_s8_legs_are_the_segment_chains() {
    // the 16-cycle leg on STREAMS is the segment chain exactly
    let l16 = Leg {
        streams: STREAMS,
        cycles: 16,
    };
    for first in (0..256).step_by(16) {
        assert_eq!(
            l16.chain(first, 256).unwrap(),
            segment_chain(first, 256).unwrap(),
            "{first}"
        );
    }
    // the 8-cycle leg is the 16-cycle chain from the same cycle cut to
    // waves first − 1 ..= first + 8 (Chain::cycles 9, as 17 is to 16)
    let t = bc::timing(&recant_spice::lal2_prefix::PICKS[0]);
    for first in (32..248).step_by(8) {
        let got = LEG_8.chain(first, 256).unwrap();
        let mut want = segment_chain(first, 256).unwrap();
        assert_eq!(want.cycles, 17);
        want.cycles = 9;
        want.signals.iter_mut().for_each(|s| s.values.truncate(10));
        assert_eq!(got, want, "{first}");
        assert_eq!(got, LEG_8.chain(first, first + 8).unwrap(), "prefix-stable");
        assert!(null_shorts(&got, &t, 8).is_empty(), "{first}");
    }
    assert!(LEG_8.chain(250, 256).is_err());
    // the seams: seg 1 → the first 8-cycle leg is seg 1 → seg 2's, and an
    // 8-cycle → 8-cycle seam is as quiet as Gate 3's 16-cycle one
    let (s1, s2) = (
        segment_chain(16, 256).unwrap(),
        segment_chain(32, 256).unwrap(),
    );
    let (l32, l40) = (LEG_8.chain(32, 256).unwrap(), LEG_8.chain(40, 256).unwrap());
    assert_eq!(seam_steps(&s1, &l32, &t, 16), seam_steps(&s1, &s2, &t, 16));
    let steps = seam_steps(&l32, &l40, &t, 8);
    let worst = steps.iter().map(|x| x.1.abs()).fold(0.0, f64::max);
    let live = steps
        .iter()
        .filter(|x| x.2 > 0.01 * t.vdd)
        .map(|x| x.1.abs())
        .fold(0.0, f64::max);
    assert!(worst <= 0.005 * t.vdd && live <= 1e-9 * t.vdd, "{steps:?}");
    // and the 8-cycle leg's sources are the 16-cycle chain's over its span
    for s in &l32.signals {
        let w = s2.get(&s.name).unwrap();
        for i in 0..=160 {
            let x = i as f64 * 8.0 * t.cycle() / 160.0;
            for l in 0..2u8 {
                assert_eq!(
                    l32.level_at(&t, s, l, x),
                    s2.level_at(&t, w, l, x),
                    "{} {x:e}",
                    s.name
                );
            }
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads the bench; no ngspice)"]
fn bank_slow_parity_s8_decks_keep_the_state_nodes() {
    // S8 on the decks: an 8-cycle leg's body has the 16-cycle segment's
    // block nodes in order, so seg 1's end state restarts it
    let _refuse = recant_spice::ngspice::refuse_runs();
    let cx = crate::bank_slow_block_symtree_g3::coupled_ctx();
    let t = &cx.timing;
    let body = |mut c: recant_spice::lal2_chain::Chain| {
        cx.apply_cells(&mut c);
        c.check().unwrap();
        cx.body(&c, t)
    };
    let (b16, b8) = (
        body(segment_chain(32, 256).unwrap()),
        body(LEG_8.chain(32, 256).unwrap()),
    );
    use recant_spice::bank_slow_block_seg::block_states;
    assert!(!block_states(&b16).is_empty());
    assert_eq!(block_states(&b16), block_states(&b8));
    assert_ne!(b16, b8, "the sources differ in length");
    assert_eq!(
        recant_spice::ngspice::audit().0,
        0,
        "an ngspice run was made"
    );
}

#[test]
fn copy_missing_rejects_nested_destination_and_copies_sibling() {
    use crate::slow_block_fixtures::copy_missing;
    let base = std::env::temp_dir().join(format!("recant-copy-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let src = base.join("src");
    let nested = src.join("scratch");
    let sibling = base.join("dst");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), "one").unwrap();
    let hit = std::panic::catch_unwind(|| copy_missing(&src, &nested));
    assert!(hit.is_err(), "nested destination must be rejected");
    assert!(!nested.exists(), "nested destination must not be created");
    std::fs::create_dir_all(&sibling).unwrap();
    std::fs::write(sibling.join("a.txt"), "keep").unwrap();
    std::fs::write(src.join("b.txt"), "two").unwrap();
    copy_missing(&src, &sibling);
    assert_eq!(
        std::fs::read_to_string(sibling.join("a.txt")).unwrap(),
        "keep"
    );
    assert_eq!(
        std::fs::read_to_string(sibling.join("b.txt")).unwrap(),
        "two"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn gate3c_law_b_c1536_recorded_outcome_is_criterion_3_primary_pass() {
    let total = 1536;
    let eta_g2 = (0.975, 0.986);
    let loop_eta = Outcome {
        cycles: total,
        held: vec![Some(511); 8],
        exits: (0, 0, 0),
        logic: true,
        eta: (0.98267, 0.98791),
        integrity: true,
    };
    let real_4x = Outcome {
        eta: (0.98192, 0.98717),
        ..loop_eta.clone()
    };
    assert_eq!(held_by(&loop_eta.held, 1023), 8);
    assert_eq!(held_by(&loop_eta.held, total - 1), 8);
    for o in [&loop_eta, &real_4x] {
        assert!(o.eta.0 >= eta_g2.0 && o.eta.1 >= eta_g2.1);
        assert!(o.eta.0 >= ETA_STEP1.0 && o.eta.1 >= ETA_STEP1.1);
        assert_eq!(verdict(o), "CRITERION 3 PRIMARY PASS");
    }
}
