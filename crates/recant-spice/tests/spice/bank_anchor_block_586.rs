//! Issue #1367 (follow-up of #586): direct 8-phase block `G_rel` measurements
//! at `FROZEN_EVEN_BUDGET = [0.50, 0.45]x` and converged 3-seed (`ramp/320`)
//! `RAIL_SEARCHED_070/060` block judge on both picks (`10 MHz SRAM 0.70 V`
//! and `1 MHz SRAM 0.60 V`).

#[cfg(feature = "opt-in")]
use recant_spice::{
    asap7, bank, bank_card_key as bck,
    bank_cosim_jobs::{Block, Ctx},
    bank_margin::{Point, RAMPS},
    bank_one_mhz as om,
    bank_phases::{self as ph, Drivers},
    bank_step::{Step, kept_card},
    bank_trap_cap::{self as tc, CapAct, CapCode, CapTrim},
    bank_trap_corners::{self as tco, TrappedEnv},
    bank_trap_g::{self as tg, GBase},
    bank_trap_rails as rl,
    harmonic::Even,
    lal2_sweep::CELL,
    ngspice,
    ngspice_budget::{Ledger, check as check_budget, recording},
    steady_margins as sm,
};
use recant_spice::{
    bank_anchor as ba, bank_block_control as bbc,
    bank_cosim::{self as bc, Pattern},
    bank_cosim_coupled::trapped_peak,
    bank_cosim_jobs::{block_body, block_bytes, block_chain},
    bank_cosim_run::BLOCK_WAVES,
    bank_margin::{self as bm, Error},
    bank_steady::not_periodic,
    bank_target::{self as bt, Params},
    cell_steady,
    clocks::{Shape, TICKS, Timing},
    devices::{Device, Pair},
    harmonic::Bank,
    lal2_prefix as px,
};
#[cfg(feature = "opt-in")]
use std::path::{Path, PathBuf};

#[cfg(feature = "opt-in")]
pub(crate) const PATS: [Pattern; 4] = [
    Pattern::Random,
    Pattern::Seeded(1),
    Pattern::Seeded(2),
    Pattern::Seeded(3),
];
const TARGETS: [Params; 2] = [bt::RAIL_SEARCHED_070, bt::RAIL_SEARCHED_060];
#[cfg(feature = "opt-in")]
pub(crate) const LABELS: [&str; 2] = ["10 MHz SRAM 0.70 V", "1 MHz SRAM 0.60 V"];
/// Estimate for metered `tick/3200` `cell_steady` `Error::Evens` (`256 MiB` vs `216.004 MiB` peak).
const FINE_CELL_BYTES: u64 = 256 << 20;

#[cfg(feature = "opt-in")]
type EtaPack = ([[f64; 2]; 2], [[f64; 2]; 2], f64);

#[cfg(feature = "opt-in")]
pub(crate) fn store_root_env(var: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from)
}

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env("RECANT_ANCHOR_BLOCK_STORE")
}

fn rs_timing(base: Timing, pick: usize) -> Timing {
    base.with_shape(Error::Target(bt::bank_of(&TARGETS[pick])).shape())
}

#[cfg(feature = "opt-in")]
pub(crate) fn ctx(cosim: &Path, pick: usize, after: usize, steps: Option<f64>) -> Ctx {
    let mut c = Ctx::new(&asap7::tools_dir(), cosim, pick).unwrap();
    kept_card(&bck::model_text(c.bench.tools()).unwrap()).unwrap();
    (c.after_waves, c.steps_per_ramp, c.threads) = (after, steps, 1);
    c
}

#[cfg(feature = "opt-in")]
pub(crate) fn switch_and_bank(
    cx: &Ctx,
    pick: usize,
    trap: &Path,
) -> (tc::SwitchUnit, &'static tc::CapBank) {
    let (vdd, b) = (cx.design.pick.vdd, &cx.bench);
    let sw = tco::measure_corner_switch(
        b.tools(),
        &b.setup.pair.nmos,
        tc::CONTACT_OHM_FIN,
        vdd,
        25.0,
        Some(trap),
    )
    .unwrap()
    .sw;
    let bank = if pick == 0 {
        &tc::DEFAULT_BANK
    } else {
        &tco::CORNER_SAFE_BANK
    };
    (sw, bank)
}

#[cfg(feature = "opt-in")]
fn verify_even_budget(cx: &Ctx, margin: &Path, pick: usize, es: &[Even; TICKS]) -> f64 {
    let (vdd, ramp, ref3) = (cx.design.pick.vdd, RAMPS[pick], Error::Phase(3, 2.0));
    let refs = [(ramp, None), (ramp, Some(Error::None)), (ramp, Some(ref3))];
    let mut jobs = refs.to_vec();
    jobs.extend((0..TICKS).map(|a| (ramp, Some(Error::Evens(rl::rot_evens(es, a))))));
    let r4 = sm::measure(&cx.bench, (vdd, false), margin, &jobs, Step::trap(400)).unwrap();
    let p4 = sm::points(&r4);
    let two4 = bm::rise(&p4, ramp, ref3).unwrap();
    let (ph, _) = tg::worst_budget(&tg::rises_evens(&p4, ramp, es).unwrap(), two4);
    assert_eq!(ph, 2, "pick {pick} worst phase != phi2");
    let ev = Error::Evens(rl::rot_evens(es, ph));
    let fine = [refs[0], refs[1], refs[2], (ramp, Some(ev))];
    let fine_step = Step::trap(3200);
    let pts: Vec<Point> = ngspice::sized(FINE_CELL_BYTES, || {
        fine.iter()
            .map(|&j| {
                let t = sm::timing(vdd, j);
                let s = cell_steady::measure(&cx.bench, (CELL, true), margin, (&t, &t), fine_step)
                    .unwrap();
                assert!(s.conserved(1e-6) && s.drift().unwrap() < 1e-4);
                Point {
                    ramp: j.0,
                    error: j.1,
                    outcome: s.outcome,
                }
            })
            .collect()
    });
    let cost_x = bm::rise(&pts, ramp, ev).unwrap() / bm::rise(&pts, ramp, ref3).unwrap();
    assert!((cost_x - ba::FROZEN_EVEN_CAL_COST_X[pick]).abs() < 5e-4);
    assert!((cost_x - ba::FROZEN_EVEN_BUDGET[pick]).abs() <= 0.005);
    cost_x
}

#[cfg(feature = "opt-in")]
pub(crate) fn coupled_at(
    cosim: &Path,
    pick: usize,
    steps: Option<f64>,
    des: bank::Design,
    tm: Option<Timing>,
    blks: &[Block],
    l: &Ledger,
) -> Vec<ph::Eight> {
    let mut tc = ctx(cosim, pick, 0, steps);
    tc.design = des;
    if let Some(t) = tm {
        tc.timing = t;
    }
    recording(l, || ph::measure(&tc, cosim, blks, &[Pattern::Random], 6)).unwrap()
}

#[cfg(feature = "opt-in")]
pub(crate) fn trapped_eta_at(
    root: &Path,
    pick: usize,
    steps: Option<f64>,
    ledger: &Ledger,
) -> ([[f64; 2]; 2], f64) {
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    let plain = ctx(&cosim, pick, 0, steps);
    let (sw, bank) = switch_and_bank(&plain, pick, &trap);
    let e = recording(ledger, || {
        TrappedEnv::build(&plain, &cosim, om::CM, sw, bank, true)
    })
    .unwrap();
    let blks = recording(ledger, || plain.blocks_for(&cosim, &[Pattern::Random])).unwrap();
    let rt = coupled_at(&cosim, pick, steps, e.trapped.clone(), None, &blks, ledger);
    assert!(blks[0].outcome.functional() && rt[0].outcome.functional());
    let t_eta =
        [Drivers::Each, Drivers::Shared].map(|x| ph::of_rails(&e.trapped, &rt[0].cycles, x).eta);
    let vdd = plain.design.pick.vdd;
    (
        t_eta,
        TICKS as f64 * (e.trapped.c0() + bank::C_REF) * vdd * vdd,
    )
}

#[cfg(feature = "opt-in")]
pub(crate) fn blocks_chunked(
    cx: &Ctx,
    cosim: &Path,
    pat: Pattern,
    ts: &[Timing],
    l: &Ledger,
) -> Vec<Block> {
    let mut out = Vec::with_capacity(ts.len());
    for chunk in ts.chunks(4) {
        out.extend(recording(l, || cx.blocks_at(cosim, pat, chunk)).unwrap());
    }
    out
}

#[cfg(feature = "opt-in")]
fn setup_pick(
    root: &Path,
    pick: usize,
    ledger: &Ledger,
    need_evens: bool,
) -> (EtaPack, Option<([Even; TICKS], f64)>) {
    let cosim = root.join("bank-cosim");
    let trap = root.join("bank-trap");
    let margin = root.join("steady-margins");
    let plain = ctx(&cosim, pick, 0, None);
    let vdd = plain.design.pick.vdd;
    let (sw, bank) = switch_and_bank(&plain, pick, &trap);
    let (trim, want) = if pick == 0 {
        (
            CapTrim::new(0.25, tc::BIAS_12_PCT, tc::PREBIAS_PPM),
            CapCode::Code(255),
        )
    } else {
        (
            tco::directional_trim(286.0, 0.25, tc::BIAS_12_PCT, tc::PREBIAS_PPM),
            CapCode::Code(169),
        )
    };
    let e = recording(ledger, || {
        TrappedEnv::build(&plain, &cosim, om::CM, sw, bank, true)
    })
    .unwrap();
    let code = tc::pick_code(&e.trapped, bank, &e.sw, 286.0, trim);
    assert_eq!(code, want, "pick {pick} trap-trim code");
    let evens = need_evens.then(|| {
        let pl = tc::drifted_plant(&e.trapped, 286.0, tc::PREBIAS_PPM);
        let sc = bbc::scaled(
            &e.model_evens(&pl, CapAct::new(bank, &e.sw, code)),
            ba::FROZEN_EVEN_SCALE[pick],
        );
        (sc, verify_even_budget(&plain, &margin, pick, &sc))
    });
    let t_rs = rs_timing(plain.timing, pick);
    let base_blks = recording(ledger, || plain.blocks_for(&cosim, &[Pattern::Random])).unwrap();
    let rs_blks = recording(ledger, || plain.blocks_at(&cosim, Pattern::Random, &[t_rs])).unwrap();
    let mut rs_des = e.trapped.clone();
    rs_des.bank = bt::bank_of(&TARGETS[pick]);
    let (rt, rtt) = std::thread::scope(|s| {
        let (c, l0, l1) = (&cosim, ledger.clone(), ledger.clone());
        let (tr0, tr1, bb, rb) = (e.trapped.clone(), rs_des.clone(), &base_blks, &rs_blks);
        let h0 = s.spawn(recant_meter::carry(move || {
            coupled_at(c, pick, None, tr0, None, bb, &l0)
        }));
        let h1 = s.spawn(recant_meter::carry(move || {
            coupled_at(c, pick, None, tr1, Some(t_rs), rb, &l1)
        }));
        (h0.join().unwrap(), h1.join().unwrap())
    });
    assert!(rt[0].outcome.functional() && rtt[0].outcome.functional());
    let drs = [Drivers::Each, Drivers::Shared];
    let t_eta = drs.map(|x| ph::of_rails(&e.trapped, &rt[0].cycles, x).eta);
    let rs_eta = drs.map(|x| ph::of_rails(&rs_des, &rtt[0].cycles, x).eta);
    let ct_v2 = TICKS as f64 * (e.trapped.c0() + bank::C_REF) * vdd * vdd;
    ((t_eta, rs_eta, ct_v2), evens)
}

#[cfg(feature = "opt-in")]
pub(crate) fn g_base(eta: [[f64; 2]; 2], d0: f64, k0: f64, ct_v2: f64) -> GBase {
    let base = [0, 1].map(|d| [0, 1].map(|s| k0 + (1.0 - eta[d][s]) * d0));
    GBase {
        base,
        eta,
        kept0: k0,
        del0: d0,
        ct_v2,
    }
}

fn span(v: &[f64]) -> (f64, f64, f64) {
    let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (lo, hi, hi - lo)
}

#[cfg(feature = "opt-in")]
pub(crate) fn finish_audit(name: &str, ledger: &Ledger, audit0: usize) {
    let (peaks, bad) = check_budget(ledger);
    assert!(bad.is_empty(), "{name} budget failed: {bad:?}");
    let (total, audit_bad) = ngspice::audit();
    assert!(audit_bad.is_empty(), "{name} audit failed: {audit_bad:?}");
    let calls = total - audit0;
    eprintln!(
        "  {name}: ledger_simulated={} ngspice_calls={calls} budget_violations=0",
        peaks.len()
    );
}

#[test]
fn bank_anchor_block_586_pinned_rules_and_periodicity() {
    assert_eq!(ba::FROZEN_EVEN_BUDGET, [0.50, 0.45]);
    assert_eq!(ba::PRIMARY_JOINT_SHARE, 0.15);
    assert_eq!(ba::STRICT_OWN_SHARE, [0.114, 0.140]);
    assert_eq!(ba::EVEN_BLOCK_G_DROP_MAX, 0.01);
    let floor_g = 1.0 - ba::EVEN_BLOCK_G_DROP_MAX;
    for pick in 0..2 {
        let cal = ba::FROZEN_EVEN_CAL_COST_X[pick];
        let bdg = ba::FROZEN_EVEN_BUDGET[pick];
        assert!(ba::FROZEN_EVEN_SCALE[pick] > 1.0 && ba::FROZEN_EVEN_SCALE[pick] < 1.05);
        assert!(cal >= bdg && cal - bdg <= 0.005);
        for dr in 0..2 {
            let min_g = ba::FROZEN_EVEN_BLOCK_G_REL[pick]
                .iter()
                .map(|r| r[dr])
                .fold(f64::INFINITY, f64::min);
            assert!((min_g - ba::FROZEN_EVEN_BLOCK_G_REL_MIN[pick][dr]).abs() < 1e-9);
            assert!(min_g >= floor_g);
        }
        let rows = &ba::RAIL_SEARCHED_BLOCK_320[pick];
        for r in rows {
            assert!(((r[1] - r[0]) - r[2]).abs() < 2e-6 && r[2] < 0.0 && r[3] > 1.0 && r[4] > 1.0);
        }
        let (noms, dks): (Vec<f64>, Vec<f64>) = rows.iter().map(|r| (r[0], r[2])).unzip();
        let dm = dks.iter().sum::<f64>() / dks.len() as f64;
        assert!(dm.abs() > span(&noms).2 && dm.abs() > span(&dks).2);
        assert!(dm.abs() < 100.0 * bbc::FLOOR);
    }
    let (mib, ev) = (1u64 << 20, [bm::EVEN; TICKS]);
    let s_ev = Shape::Evens(Bank::ideal(9), ev);
    let s_rs = Shape::Harmonic(bt::bank_of(&TARGETS[0]));
    assert_eq!(block_bytes(18, &s_ev, None), 189 * mib);
    assert_eq!(block_bytes(18, &s_rs, Some(320.0)), 441 * mib);
    assert!(trapped_peak(8, 7, 3) > 621 * mib && trapped_peak(8, 7, 3) < 2 * 621 * mib);
    const {
        assert!(FINE_CELL_BYTES > 226_496_512);
    }
    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let pair = Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    };
    let chain = block_chain(Pattern::Seeded(1), false, 1);
    for pick in 0..2 {
        let base = bc::timing(&px::PICKS[pick]);
        let ev_t = base.with_shape(Error::Evens(ev).shape());
        let rs_t = rs_timing(base, pick);
        let w = (
            BLOCK_WAVES as f64 * base.cycle(),
            (BLOCK_WAVES + 1) as f64 * base.cycle(),
        );
        for (t, st) in [(&ev_t, None), (&rs_t, None), (&rs_t, Some(320.0))] {
            let body = block_body((&chain, &pair, None), (t, None), st);
            let bad = not_periodic(&body, w, t.tick() / 40.0, cell_steady::SLACK)
                .into_iter()
                .any(|n| n.starts_with("Vph") || n.starts_with("Vcl"));
            assert!(!bad, "pick {pick} step {st:?} non-periodic");
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1367 direct FROZEN_EVEN_BUDGET block G_rel)"]
fn frozen_even_budget_block() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let cosim = root.join("bank-cosim");
    for (pick, &lbl) in LABELS.iter().enumerate() {
        let ((t_eta, rs_eta, ct_v2), ev_opt) = setup_pick(&root, pick, &ledger, true);
        let (evens, cal) = ev_opt.unwrap();
        let cx = ctx(&cosim, pick, 1, None);
        let ev_t = cx.timing.with_shape(Error::Evens(evens).shape());
        let rs_t = rs_timing(cx.timing, pick);
        let bdg = ba::FROZEN_EVEN_BUDGET[pick];
        let sc = ba::FROZEN_EVEN_SCALE[pick];
        eprintln!("=== {lbl} #1367 FROZEN_EVEN_BUDGET ({bdg:.2}x cal={cal:.4}x scale={sc:.4}) ===");
        let mut min_g = [f64::INFINITY; 2];
        for (pi, pat) in PATS.into_iter().enumerate() {
            let ts = [cx.timing, ev_t, rs_t];
            let blks = recording(&ledger, || cx.blocks_at(&cosim, pat, &ts)).unwrap();
            let (d0, k0) = rl::block_energy(&blks[0]);
            let gb_nom = g_base(t_eta, d0, k0, ct_v2);
            let gb_rs = GBase {
                eta: rs_eta,
                ..gb_nom
            };
            let cases = [
                ("nominal", &blks[0], &gb_nom),
                ("evens_budget", &blks[1], &gb_nom),
                ("rail_searched", &blks[2], &gb_rs),
            ];
            for (cname, blk, gb) in cases {
                assert!(blk.outcome.functional(), "{lbl} {pat:?} {cname}");
                let (del, kept) = rl::block_energy(blk);
                let g = gb.g(kept, del, 0.0);
                let (ge, gs, r) = (g[0], g[1], del / d0);
                let (kp, dk, ps) = (
                    100.0 * kept / d0,
                    100.0 * (kept - k0) / d0,
                    format!("{pat:?}"),
                );
                eprintln!(
                    "  | {ps:<10} | {cname:<13} | ok | {r:.6} | {kp:.6} | {dk:+.6} | {ge:.6?} | {gs:.6?} |"
                );
                if cname == "evens_budget" {
                    let pin = ba::FROZEN_EVEN_BLOCK_G_REL[pick][pi];
                    let fg = 1.0 - ba::EVEN_BLOCK_G_DROP_MAX;
                    assert!(ge[0] >= fg && gs[0] >= fg);
                    assert!((ge[0] - pin[0]).abs() < 1e-5 && (gs[0] - pin[1]).abs() < 1e-5);
                    min_g = [min_g[0].min(ge[0]), min_g[1].min(gs[0])];
                }
            }
        }
        let pm = ba::FROZEN_EVEN_BLOCK_G_REL_MIN[pick];
        assert!((min_g[0] - pm[0]).abs() < 1e-5 && (min_g[1] - pm[1]).abs() < 1e-5);
    }
    finish_audit("frozen_even_budget_block", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1367 converged ramp/320 RAIL_SEARCHED 3-seed judge)"]
fn rail_searched_block_converged() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let cosim = root.join("bank-cosim");
    let etas = [
        setup_pick(&root, 0, &ledger, false).0,
        setup_pick(&root, 1, &ledger, false).0,
    ];
    let seeds = &PATS[1..];
    let mut by_pick: [Vec<Vec<Block>>; 2] = [Vec::new(), Vec::new()];
    for &seed in seeds {
        let (r0, r1) = std::thread::scope(|s| {
            let run = |pick: usize| {
                let (l, c) = (ledger.clone(), cosim.clone());
                move || {
                    let cx = ctx(&c, pick, 1, Some(320.0));
                    let rs = rs_timing(cx.timing, pick);
                    recording(&l, || cx.blocks_at(&c, seed, &[cx.timing, rs])).unwrap()
                }
            };
            let h0 = s.spawn(recant_meter::carry(run(0)));
            let h1 = s.spawn(recant_meter::carry(run(1)));
            (h0.join().unwrap(), h1.join().unwrap())
        });
        by_pick[0].push(r0);
        by_pick[1].push(r1);
    }
    for (pick, seed_runs) in by_pick.iter().enumerate() {
        let (t_eta, rs_eta, ct_v2) = etas[pick];
        let lbl = LABELS[pick];
        eprintln!("=== {lbl} #1367 RAIL_SEARCHED converged block judge (ramp/320) ===");
        let (mut noms, mut dks, mut g_e, mut g_s) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (si, (seed, blks)) in seeds.iter().zip(seed_runs).enumerate() {
            assert!(blks[0].outcome.functional() && blks[1].outcome.functional());
            let ((d0, k0), (dr, kr)) = (rl::block_energy(&blks[0]), rl::block_energy(&blks[1]));
            let gb = GBase {
                eta: rs_eta,
                ..g_base(t_eta, d0, k0, ct_v2)
            };
            let g = gb.g(kr, dr, 0.0);
            let (np, rp, dk) = (100.0 * k0 / d0, 100.0 * kr / d0, 100.0 * (kr - k0) / d0);
            let got = [np, rp, dk, g[0][0], g[1][0]];
            for (a, b) in got.into_iter().zip(ba::RAIL_SEARCHED_BLOCK_320[pick][si]) {
                assert!((a - b).abs() < 1e-5, "{pick} {seed:?}: {a} vs {b}");
            }
            noms.push(np);
            dks.push(dk);
            g_e.push(g[0][0]);
            g_s.push(g[1][0]);
            let (ge, gs, r, ss) = (g[0], g[1], dr / d0, format!("{seed:?}"));
            eprintln!(
                "  | {ss:<9} | ok | {r:.6} | {np:.6} | {rp:.6} | {dk:+.6} | {ge:.6?} | {gs:.6?} |"
            );
        }
        let ((n0, n1, n_sp), (d0, d1, d_sp)) = (span(&noms), span(&dks));
        let dm = dks.iter().sum::<f64>() / dks.len() as f64;
        let ((e0, e1, e_sp), (s0, s1, s_sp)) = (span(&g_e), span(&g_s));
        assert!(dm < 0.0 && dm.abs() > n_sp && dm.abs() > d_sp && dm.abs() < 100.0 * bbc::FLOOR);
        eprintln!(
            "  3-seed {lbl}: nom=[{n0:.6}..{n1:.6}] sp={n_sp:.6} | dkept={dm:+.6} [{d0:+.6}..{d1:+.6}] sp={d_sp:.6} (< FLOOR 0.05) | G Each=[{e0:.6}..{e1:.6}] sp={e_sp:.6} Shared=[{s0:.6}..{s1:.6}] sp={s_sp:.6}"
        );
    }
    finish_audit("rail_searched_block_converged", &ledger, audit0);
}
