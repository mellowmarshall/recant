//! Issue #1385 (follow-up of #586): coupled `G` step convergence across
//! `ramp/40..640` and block-model-screened 256-pattern joint block validation
//! at `PRIMARY_JOINT_SHARE = 0.15` on both picks (`10 MHz SRAM 0.70 V` and
//! `1 MHz SRAM 0.60 V`).

use crate::bank_anchor_block_586::{
    LABELS, PATS, coupled_at, ctx, finish_audit, g_base, store_root_env, switch_and_bank,
};
use recant_spice::{
    bank, bank_anchor as ba,
    bank_cosim::Pattern,
    bank_cosim_coupled::coupled_deck,
    bank_cosim_jobs::{Block, Ctx, block_body, block_chain},
    bank_cosim_run::{BLOCK_WAVES, COSIM_WAVES, design},
    bank_margin::{Error, HARMONICS},
    bank_margins as ms, bank_one_mhz as om,
    bank_phases::{self as ph, Drivers},
    bank_steady::not_periodic,
    bank_step::{converged_at, extrapolate, order},
    bank_trace::Stage,
    bank_trap_corners::TrappedEnv,
    bank_trap_rails as rl, cell_steady,
    clocks::{TICKS, Timing},
    coupled_steady::sines_periodic,
    devices::{Device, Pair},
    lal2_prefix as px, ngspice,
    ngspice_budget::{Ledger, recording},
};
use std::path::{Path, PathBuf};

const STEPS: [u32; 5] = [40, 80, 160, 320, 640];

#[derive(Clone, Copy)]
struct StepRow {
    step: u32,
    del0: f64,
    kept0: f64,
    u_eta: [[f64; 2]; 2],
    t_eta: [[f64; 2]; 2],
    g: [[f64; 2]; 2],
    ct_v2: f64,
}

fn store_root() -> PathBuf {
    store_root_env("RECANT_ANCHOR_JOINT_STORE")
}

fn step_opt(st: u32) -> Option<f64> {
    (st != 40).then_some(st as f64)
}

fn pick_dev(pick: usize) -> ms::Device {
    if pick == 0 {
        ms::SRAM_070
    } else {
        ms::SRAM_060
    }
}

fn trapped_eta_at(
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

fn blocks_chunked(cx: &Ctx, cosim: &Path, pat: Pattern, ts: &[Timing], l: &Ledger) -> Vec<Block> {
    let mut out = Vec::with_capacity(ts.len());
    for chunk in ts.chunks(4) {
        out.extend(recording(l, || cx.blocks_at(cosim, pat, chunk)).unwrap());
    }
    out
}

fn joint_err(set: ms::Set, pflip: u8, aflip: u8) -> Error {
    Error::Joint {
        set,
        phase: ba::PRIMARY_JOINT_SHARE,
        amp: ba::PRIMARY_JOINT_SHARE,
        pflip,
        aflip,
    }
}

#[test]
fn bank_anchor_joint_586_model_and_deck_periodicity() {
    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let pair = Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    };
    let chain = block_chain(Pattern::Random, false, 1);
    let cchain = px::chain(&Pattern::Random.waves(COSIM_WAVES));
    let stage = Stage::of_data().unwrap();
    for pick in 0..2 {
        let base = recant_spice::bank_cosim::timing(&px::PICKS[pick]);
        let jt = base.with_shape(joint_err(pick_dev(pick).set, 3, 9).shape());
        let w = (
            BLOCK_WAVES as f64 * base.cycle(),
            (BLOCK_WAVES + 1) as f64 * base.cycle(),
        );
        for st in [None, Some(320.0)] {
            let body = block_body((&chain, &pair, None), (&jt, None), st);
            let bad = not_periodic(&body, w, jt.tick() / 40.0, cell_steady::SLACK)
                .into_iter()
                .any(|n| n.starts_with("Vph") || n.starts_with("Vcl"));
            assert!(!bad, "pick {pick} joint step {st:?} non-periodic");
        }
        let des = design(pick, &stage);
        let blk = block_body((&cchain, &pair, None), (&base, None), Some(640.0));
        let n = des.bank.harmonics().count();
        let rails: Vec<_> = (0..TICKS)
            .map(|ph| recant_spice::bank_cosim_coupled::Banked {
                ph,
                split: recant_spice::bank_cosim::Split {
                    c_block: 7e-15,
                    replicas: 1000,
                    rest: bank::Load {
                        c: bank::C_REF - 7e-12,
                        tau: stage.tau,
                    },
                },
                drive: recant_spice::bank_cosim::Drive {
                    j: vec![bank::Cx::new(1e-6, 2e-7); n],
                    dc: 1e-7,
                },
                control: None,
                even: None,
            })
            .collect();
        let cd = coupled_deck(&blk, &des, &base, &rails).unwrap();
        assert_eq!(sines_periodic(&cd, &base, COSIM_WAVES), (true, TICKS * 5));
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1385 coupled G step convergence ramp/40..640)"]
fn coupled_g_step_convergence() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    let mut rows: [Vec<StepRow>; 2] = [Vec::new(), Vec::new()];
    for st in STEPS {
        let sopt = step_opt(st);
        let envs = std::thread::scope(|sc| {
            let prep = |pick: usize| {
                let (c, tr, l) = (&cosim, &trap, ledger.clone());
                move || {
                    let plain = ctx(c, pick, 0, sopt);
                    let (sw, bank) = switch_and_bank(&plain, pick, tr);
                    let (trapped, del0, kept0) = {
                        let e =
                            recording(&l, || TrappedEnv::build(&plain, c, om::CM, sw, bank, true))
                                .unwrap();
                        (e.trapped, e.del0, e.kept0)
                    };
                    let blks = recording(&l, || plain.blocks_for(c, &[Pattern::Random])).unwrap();
                    assert!(blks[0].outcome.functional());
                    let vdd = plain.design.pick.vdd;
                    let ct_v2 = TICKS as f64 * (trapped.c0() + bank::C_REF) * vdd * vdd;
                    (plain.design, trapped, del0, kept0, ct_v2, blks)
                }
            };
            let h0 = sc.spawn(recant_meter::carry(prep(0)));
            let h1 = sc.spawn(recant_meter::carry(prep(1)));
            [h0.join().unwrap(), h1.join().unwrap()]
        });
        let cpl = std::thread::scope(|sc| {
            let (c, b0, b1) = (&cosim, &envs[0].5, &envs[1].5);
            let (d0p, d0t, d1p, d1t) = (
                envs[0].0.clone(),
                envs[0].1.clone(),
                envs[1].0.clone(),
                envs[1].1.clone(),
            );
            let (l0, l1, l2, l3) = (
                ledger.clone(),
                ledger.clone(),
                ledger.clone(),
                ledger.clone(),
            );
            let h0p = sc.spawn(recant_meter::carry(move || {
                coupled_at(c, 0, sopt, d0p, None, b0, &l0)
            }));
            let h0t = sc.spawn(recant_meter::carry(move || {
                coupled_at(c, 0, sopt, d0t, None, b0, &l1)
            }));
            let h1p = sc.spawn(recant_meter::carry(move || {
                coupled_at(c, 1, sopt, d1p, None, b1, &l2)
            }));
            let h1t = sc.spawn(recant_meter::carry(move || {
                coupled_at(c, 1, sopt, d1t, None, b1, &l3)
            }));
            [
                (h0p.join().unwrap(), h0t.join().unwrap()),
                (h1p.join().unwrap(), h1t.join().unwrap()),
            ]
        });
        let drs = [Drivers::Each, Drivers::Shared];
        for pick in 0..2 {
            let (rp, rt) = &cpl[pick];
            assert!(rp[0].outcome.functional() && rt[0].outcome.functional());
            let u_eta = drs.map(|x| ph::of_rails(&envs[pick].0, &rp[0].cycles, x).eta);
            let t_eta = drs.map(|x| ph::of_rails(&envs[pick].1, &rt[0].cycles, x).eta);
            let (del0, kept0, ct_v2) = (envs[pick].2, envs[pick].3, envs[pick].4);
            let g = ba::coupled_g(u_eta, t_eta, del0, kept0, ct_v2);
            rows[pick].push(StepRow {
                step: st,
                del0,
                kept0,
                u_eta,
                t_eta,
                g,
                ct_v2,
            });
        }
    }
    for (pick, &lbl) in LABELS.iter().enumerate() {
        let rs = &rows[pick];
        let f = rs[4];
        let (tol_g, tol_p) = ba::coupled_g_tols(f.u_eta, f.t_eta, f.del0, f.kept0, f.ct_v2);
        eprintln!("=== {lbl} #1385 coupled G step convergence (Random, after_waves=0) ===");
        eprintln!(
            "  ct_v2={:.8e} J | tol_g={tol_g:.6?} | tol_paired={tol_p:.6?}",
            f.ct_v2
        );
        for r in rs {
            assert!(
                (r.ct_v2 - f.ct_v2).abs() < 1e-18,
                "{lbl} ct_v2 step-invariant"
            );
            let g_eta = ba::coupled_g(r.u_eta, r.t_eta, f.del0, f.kept0, f.ct_v2);
            let g_blk = ba::coupled_g(f.u_eta, f.t_eta, r.del0, r.kept0, f.ct_v2);
            let de = [0, 1].map(|d| [0, 1].map(|s| g_eta[d][s] - f.g[d][s]));
            let db = [0, 1].map(|d| [0, 1].map(|s| g_blk[d][s] - f.g[d][s]));
            let du = (0..2)
                .flat_map(|d| (0..2).map(move |s| (r.u_eta[d][s] - f.u_eta[d][s]).abs()))
                .fold(0.0, f64::max);
            let dt = (0..2)
                .flat_map(|d| (0..2).map(move |s| (r.t_eta[d][s] - f.t_eta[d][s]).abs()))
                .fold(0.0, f64::max);
            eprintln!(
                "  | ramp/{:<3} | del0={:.6} fJ | kept={:.6} pt | u_eta={:.8?} | t_eta={:.8?} | G={:.6?} | dG_eta={:+.6?} | dG_blk={:+.6?} | max|du|={du:.2e} max|dt|={dt:.2e} |",
                r.step,
                r.del0 * 1e15,
                100.0 * r.kept0 / r.del0,
                r.u_eta,
                r.t_eta,
                r.g,
                de,
                db
            );
        }
        for (d, dname) in [(0, "Each"), (1, "Shared")] {
            for (s, sname) in [(0, "lo"), (1, "hi")] {
                let series: Vec<(u32, f64)> = rs.iter().map(|r| (r.step, r.g[d][s])).collect();
                let cg = converged_at(&series, tol_g[d][s]);
                let cp = converged_at(&series, tol_p[d][s]);
                assert_eq!(cg, Some(ba::COUPLED_G_CONVERGED_STEPS[pick][d][s]));
                assert!((f.g[d][s] - ba::COUPLED_G_640[pick][d][s]).abs() < 1e-5);
                let ord = order(series[2].1, series[3].1, series[4].1);
                let ext = ord.map(|p| extrapolate(series[3].1, series[4].1, p));
                eprintln!(
                    "  {dname}_{sname}: conv_tol_g={cg:?} conv_paired={cp:?} | move_320_640={:.6e} tol_g={:.6e} tol_p={:.6e} | ord={ord:?} extrap={ext:?}",
                    (series[3].1 - series[4].1).abs(),
                    tol_g[d][s],
                    tol_p[d][s]
                );
            }
        }
    }
    finish_audit("coupled_g_step_convergence", &ledger, audit0);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1385 block-screened 256-pattern joint validation)"]
fn joint_256_block_screened() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let cosim = root.join("bank-cosim");
    let mut worst_by_pick = [(0u8, 0u8); 2];
    let mut eta320 = [([[0.0; 2]; 2], 0.0); 2];
    for (pick, &lbl) in LABELS.iter().enumerate() {
        let dev = pick_dev(pick);
        let (t_eta_40, ct_v2) = trapped_eta_at(&root, pick, None, &ledger);
        eta320[pick] = trapped_eta_at(&root, pick, Some(320.0), &ledger);
        let cx = ctx(&cosim, pick, 1, None);
        let base_t = cx.timing;
        let mut probe_errs = vec![Error::None];
        for k in HARMONICS {
            probe_errs.extend([
                Error::Phase(k, 2.0),
                Error::Phase(k, -2.0),
                Error::Amp(k, 2.0),
                Error::Amp(k, -2.0),
            ]);
        }
        let probe_ts: Vec<Timing> = probe_errs
            .iter()
            .map(|e| base_t.with_shape(e.shape()))
            .collect();
        let pblks = blocks_chunked(&cx, &cosim, Pattern::Random, &probe_ts, &ledger);
        assert!(pblks.iter().all(|b| b.outcome.functional()));
        let (d0, k0) = rl::block_energy(&pblks[0]);
        assert!((100.0 * k0 / d0 - ba::BLOCK_KEPT_PT[pick]).abs() < 5e-4);
        let gb_nom = g_base(t_eta_40, d0, k0, ct_v2);
        let mut coef = [[0.0; 4]; 8];
        eprintln!(
            "=== {lbl} #1385 single-harmonic 2nd-order fit (Random, after_waves=1, ramp/40) ==="
        );
        eprintln!(
            "  nom: d0={:.6} fJ kept0={:.6} pt t_eta_40={t_eta_40:.8?}",
            d0 * 1e15,
            100.0 * k0 / d0
        );
        for (i, &k) in HARMONICS.iter().enumerate() {
            coef[i] = ba::fit_joint_axis(
                d0,
                k0,
                rl::block_energy(&pblks[1 + 4 * i]),
                rl::block_energy(&pblks[2 + 4 * i]),
                2.0,
            );
            coef[i + 4] = ba::fit_joint_axis(
                d0,
                k0,
                rl::block_energy(&pblks[3 + 4 * i]),
                rl::block_energy(&pblks[4 + 4 * i]),
                2.0,
            );
            let (cp, ca) = (coef[i], coef[i + 4]);
            eprintln!(
                "  k={k} ph=[{:+.6e}, {:+.6e}, {:+.6e}, {:+.6e}] amp=[{:+.6e}, {:+.6e}, {:+.6e}, {:+.6e}]",
                cp[0], cp[1], cp[2], cp[3], ca[0], ca[1], ca[2], ca[3]
            );
        }
        let ranked = ba::rank_joint_256(&coef, &dev.set, &gb_nom);
        let rank_of = |p: u8, a: u8| ranked.iter().position(|r| r.0 == p && r.1 == a).unwrap() + 1;
        let mut val_pats: Vec<(u8, u8)> = Vec::new();
        let mut push_uniq = |p: u8, a: u8| {
            if !val_pats.contains(&(p, a)) {
                val_pats.push((p, a));
            }
        };
        for r in &ranked[..8] {
            push_uniq(r.0, r.1);
        }
        push_uniq(ranked[255].0, ranked[255].1);
        push_uniq(ranked[254].0, ranked[254].1);
        push_uniq(0, 0);
        push_uniq(3, 9);
        let val_ts: Vec<Timing> = val_pats
            .iter()
            .map(|&(p, a)| base_t.with_shape(joint_err(dev.set, p, a).shape()))
            .collect();
        let vblks = blocks_chunked(&cx, &cosim, Pattern::Random, &val_ts, &ledger);
        eprintln!(
            "=== {lbl} #1385 256-pattern validation ({} unique pats, fixed nominal trapped eta) ===",
            val_pats.len()
        );
        eprintln!(
            "  model: worst=({},{}) pred={:.6} | best=({},{}) pred={:.6} | rank(0,0)={} rank(3,9)={}",
            ranked[0].0,
            ranked[0].1,
            ranked[0].4,
            ranked[255].0,
            ranked[255].1,
            ranked[255].4,
            rank_of(0, 0),
            rank_of(3, 9),
        );
        let (mut preds, mut acts, mut scored) = (Vec::new(), Vec::new(), Vec::new());
        let (mut max_ee, mut max_es, mut max_em) = (0.0f64, 0.0f64, 0.0f64);
        for (&(p, a), blk) in val_pats.iter().zip(&vblks) {
            assert!(blk.outcome.functional(), "{lbl} pat({p},{a}) failed");
            let (del, kept) = rl::block_energy(blk);
            let g = gb_nom.g(kept, del, 0.0);
            let (ae, as_, am) = (g[0][0], g[1][0], g[0][0].min(g[1][0]));
            assert!(ae >= ba::JOINT_BLOCK_G_REL_MIN && as_ >= ba::JOINT_BLOCK_G_REL_MIN);
            let (pe, ps, pm) = ba::predict_joint_g(&coef, &dev.set, &gb_nom, p, a);
            max_ee = max_ee.max((pe - ae).abs());
            max_es = max_es.max((ps - as_).abs());
            max_em = max_em.max((pm - am).abs());
            preds.push(pm);
            acts.push(am);
            scored.push((p, a, ae, as_, am));
            eprintln!(
                "  | pat({p:>2},{a:>2}) | r={:>3} | del/d0={:.6} | kept={:.6} pt | pred=({pe:.6},{ps:.6}) | act=({ae:.6},{as_:.6}) | err=({:+.6},{:+.6}) |",
                rank_of(p, a),
                del / d0,
                100.0 * kept / d0,
                pe - ae,
                ps - as_
            );
        }
        let (rho, conc, tot) = ba::rank_agreement(&preds, &acts);
        scored.sort_by(|a, b| a.4.total_cmp(&b.4).then((a.0, a.1).cmp(&(b.0, b.1))));
        let (w0, w1) = (scored[0], scored[1]);
        worst_by_pick[pick] = (w0.0, w0.1);
        let p39 = scored.iter().find(|x| x.0 == 3 && x.1 == 9).unwrap();
        assert_eq!((w0.0, w0.1), ba::JOINT_256_WORST_PAT[pick]);
        assert!(
            w0.4 < p39.4,
            "{lbl} worst pat not strictly worse than pat(3,9)"
        );
        assert!((w0.2 - ba::JOINT_256_WORST_G_REL_40[pick][0]).abs() < 1e-5);
        assert!((w0.3 - ba::JOINT_256_WORST_G_REL_40[pick][1]).abs() < 1e-5);
        assert!((p39.2 - ba::JOINT_256_PAT39_G_REL_40[pick][0]).abs() < 1e-5);
        assert!((p39.3 - ba::JOINT_256_PAT39_G_REL_40[pick][1]).abs() < 1e-5);
        assert!((max_ee.max(max_es) - ba::JOINT_256_MODEL_MAX_ERR[pick]).abs() < 1e-5);
        eprintln!(
            "  SUMMARY {lbl}: max|err| Each={max_ee:.6} Shared={max_es:.6} min={max_em:.6} | rho={rho:.6} conc={conc}/{tot} | worst=({},{}) r={} act=({:.6},{:.6}) vs (3,9)=({:.6},{:.6}) d={:+.6} strictly_worse={} | 2nd=({},{}) act=({:.6},{:.6})",
            w0.0,
            w0.1,
            rank_of(w0.0, w0.1),
            w0.2,
            w0.3,
            p39.2,
            p39.3,
            w0.4 - p39.4,
            w0.4 < p39.4,
            w1.0,
            w1.1,
            w1.2,
            w1.3
        );
        let top2 = [(w0.0, w0.1), (w1.0, w1.1)];
        let ts_s = [
            base_t,
            base_t.with_shape(joint_err(dev.set, top2[0].0, top2[0].1).shape()),
            base_t.with_shape(joint_err(dev.set, top2[1].0, top2[1].1).shape()),
        ];
        for &seed in &PATS[1..] {
            let blks = blocks_chunked(&cx, &cosim, seed, &ts_s, &ledger);
            assert!(blks.iter().all(|b| b.outcome.functional()));
            let (ds, ks) = rl::block_energy(&blks[0]);
            let gb_s = g_base(t_eta_40, ds, ks, ct_v2);
            for (idx, &(p, a)) in top2.iter().enumerate() {
                let (del, kept) = rl::block_energy(&blks[idx + 1]);
                let g = gb_s.g(kept, del, 0.0);
                assert!(
                    g[0][0] >= ba::JOINT_BLOCK_G_REL_MIN && g[1][0] >= ba::JOINT_BLOCK_G_REL_MIN
                );
                eprintln!(
                    "    | {seed:?} | pat({p:>2},{a:>2}) | del/d0={:.6} | kept={:.6} pt | Each={:.6?} | Shared={:.6?} |",
                    del / ds,
                    100.0 * kept / ds,
                    g[0],
                    g[1]
                );
            }
        }
    }
    let blks320 = std::thread::scope(|sc| {
        let (c, l0, l1) = (&cosim, ledger.clone(), ledger.clone());
        let ((p0, a0), (p1, a1)) = (worst_by_pick[0], worst_by_pick[1]);
        let (s0, s1) = (pick_dev(0).set, pick_dev(1).set);
        let h0 = sc.spawn(recant_meter::carry(move || {
            let cx = ctx(c, 0, 1, Some(320.0));
            let jt = cx.timing.with_shape(joint_err(s0, p0, a0).shape());
            recording(&l0, || cx.blocks_at(c, Pattern::Random, &[cx.timing, jt])).unwrap()
        }));
        let h1 = sc.spawn(recant_meter::carry(move || {
            let cx = ctx(c, 1, 1, Some(320.0));
            let jt = cx.timing.with_shape(joint_err(s1, p1, a1).shape());
            recording(&l1, || cx.blocks_at(c, Pattern::Random, &[cx.timing, jt])).unwrap()
        }));
        [h0.join().unwrap(), h1.join().unwrap()]
    });
    for (pick, &lbl) in LABELS.iter().enumerate() {
        let blks = &blks320[pick];
        assert!(blks[0].outcome.functional() && blks[1].outcome.functional());
        let ((d0, k0), (del, kept)) = (rl::block_energy(&blks[0]), rl::block_energy(&blks[1]));
        let (t_eta_320, ct_v2) = eta320[pick];
        let g = g_base(t_eta_320, d0, k0, ct_v2).g(kept, del, 0.0);
        assert!(g[0][0] >= ba::JOINT_BLOCK_G_REL_MIN && g[1][0] >= ba::JOINT_BLOCK_G_REL_MIN);
        assert!((g[0][0] - ba::JOINT_256_WORST_G_REL_320[pick][0]).abs() < 1e-5);
        assert!((g[1][0] - ba::JOINT_256_WORST_G_REL_320[pick][1]).abs() < 1e-5);
        let (p, a) = worst_by_pick[pick];
        eprintln!(
            "  CONVERGED ramp/320 {lbl} pat({p},{a}): nom_kept={:.6} pt | del/d0={:.6} | kept={:.6} pt | Each={:.6?} | Shared={:.6?}",
            100.0 * k0 / d0,
            del / d0,
            100.0 * kept / d0,
            g[0],
            g[1]
        );
    }
    finish_audit("joint_256_block_screened", &ledger, audit0);
}
