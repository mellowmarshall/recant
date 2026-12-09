//! Live `ngspice 45.2` and `0`-`ngspice` store-replay runners for issue #1489
//! (Refs #586): `CORNER_SAFE_BANK` parasitics, real BSIM-CMG switched-`C_L`
//! coupled 8-phase corner rescue, and multi-seed (`Seeded(1..=3)`) extreme
//! bounding-corner ideal-trap coupled `η` / `#142 G`.

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank::{self, Design};
use crate::bank_anchor as ba;
use crate::bank_card_key as bck;
use crate::bank_corner_g::{
    self as bcg, BOUNDING_CORNERS, PINNED_COUPLED_BLOCK, PINNED_COUPLED_FUNCTIONAL,
    PINNED_COUPLED_U_ETA,
};
use crate::bank_corner_parasitics::{
    ArrayWiring, MOM_SCALES, PARASITIC_CASES, WiringTier, act_series_r_parasitic,
    measure_actuator_rez, mom_trim_coverage,
};
use crate::bank_corner_real_trap::{EXTREME_CORNERS, REAL_TRAP_CASES, SEEDS, measure_cap_coupled};
use crate::bank_corner_real_trap_pins as pins;
use crate::bank_cosim::Pattern;
use crate::bank_cosim_deck::CapActDeck;
use crate::bank_cosim_jobs::{Block, Ctx};
use crate::bank_cosim_run::design;
use crate::bank_even::with_traps;
use crate::bank_one_mhz as om;
use crate::bank_phases::{self as ph, Drivers};
use crate::bank_step::kept_card;
use crate::bank_trace::Stage;
use crate::bank_trap_cap::{self as tc, SwitchUnit};
use crate::bank_trap_corners::{self as tco, CORNER_SAFE_BANK};
use crate::bank_trap_rails as rl;
use crate::clocks::TICKS;
use crate::lal2_prefix as px;
use crate::ngspice_budget::{Ledger, recording};
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{self as vf, Cond};

/// Pick display labels (`[10 MHz SRAM 0.70 V, 1 MHz SRAM 0.60 V]`).
pub const LABELS: [&str; 2] = ["10 MHz SRAM 0.70 V", "1 MHz SRAM 0.60 V"];

/// Relative energy balance limit `|replaced - sustained| / delivered` (matching `bank_phases.rs`).
pub const BALANCE_REL_MAX: f64 = 1e-3;

/// Build co-simulation [`Ctx`] at `(pick, cond)` with `after_waves = 0`, `ramp/40`, `threads = 2`.
pub fn ctx_at(cosim: &Path, pick: usize, cond: Cond) -> Ctx {
    let mut c = Ctx::new_at(&asap7::tools_dir(), cosim, pick, cond).unwrap();
    if cond == Cond::TYPICAL {
        kept_card(&bck::model_text(c.bench.tools()).unwrap()).unwrap();
    }
    (c.after_waves, c.steps_per_ramp, c.threads) = (0, None, 2);
    c
}

/// Run or replay Part 3: 18 live `ngspice 45.2` parasitic full-actuator `.op`/`.ac`
/// points + `±10 %` / `±15 %` BEOL MOM trim-coverage table.
pub fn run_parasitics(root: &Path, check_pins: bool) {
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    std::fs::create_dir_all(&cosim).unwrap();
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv"))).unwrap();
    let stage = Stage::of_data().unwrap();
    let ds = [0, 1].map(|p| with_traps(&design(p, &stage), om::CM));
    let (vdds, f0s) = (
        [px::PICKS[0].vdd, px::PICKS[1].vdd],
        [px::PICKS[0].hz, px::PICKS[1].hz],
    );
    let aw89 = ArrayWiring::derive(&CORNER_SAFE_BANK, WiringTier::M89Overlay);
    let aw67 = ArrayWiring::derive(&CORNER_SAFE_BANK, WiringTier::M67Spine);
    eprintln!(
        "=== #1489 CORNER_SAFE_BANK wiring (asap7_setrc.tcl): MOM={:.4} fF/um^2 L_trap={:.2} um R_comb={:.4} ohm ===",
        aw89.mom_density_f_per_m2 * 1e3,
        aw89.trap_side_um,
        aw89.r_comb_cell_25c,
    );
    eprintln!(
        "  M89Overlay(25C): R_via={:.2} R_bp={:.4} R_bus={:.4} | M67Spine(25C): R_via={:.2} R_bp={:.4} R_bus={:.4}",
        aw89.r_via_fin_25c,
        aw89.r_bypass_local_25c,
        aw89.r_bus_array_25c,
        aw67.r_via_fin_25c,
        aw67.r_bypass_local_25c,
        aw67.r_bus_array_25c,
    );
    eprintln!("=== #1489 live ngspice 45.2 parasitic Re Z_act (k=2) vs analytic ===");
    for (idx, c) in PARASITIC_CASES.iter().enumerate() {
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, c.cond).unwrap();
        let (bt, nmos) = (b.tools(), &b.setup.pair.nmos);
        if c.cond == Cond::TYPICAL {
            kept_card(&bck::model_text(bt).unwrap()).unwrap();
        }
        let r_fin = c.cfg.r_fin_at(&CORNER_SAFE_BANK, c.cond.temp);
        let sw =
            tco::measure_corner_switch(bt, nmos, r_fin, vdds[c.pick], c.cond.temp, Some(&trap))
                .unwrap()
                .sw;
        let pt = measure_actuator_rez(
            bt,
            nmos,
            &CORNER_SAFE_BANK,
            c.code,
            c.cfg,
            (f0s[c.pick], vdds[c.pick], c.cond.temp),
            Some(&trap),
        )
        .unwrap();
        let an = act_series_r_parasitic(
            &CORNER_SAFE_BANK,
            &sw,
            c.code,
            c.cfg,
            c.cond.temp,
            ds[c.pick].w(2),
        );
        assert!(
            (pt.r_ohm[0] / an - 1.0).abs() < 5e-3,
            "case {idx} SPICE {:.6} vs analytic {:.6}",
            pt.r_ohm[0],
            an
        );
        if check_pins {
            let pin = pins::PINNED_PARASITIC_REZ[idx];
            assert!(
                (pt.r_ohm[0] / pin[0] - 1.0).abs() < 1e-4
                    && (pt.c_f[0] * 1e12 / pin[1] - 1.0).abs() < 1e-4,
                "case {idx} pin mismatch: [{:.6}, {:.4}] vs {pin:?}",
                pt.r_ohm[0],
                pt.c_f[0] * 1e12
            );
        }
        eprintln!(
            "  [{idx:02}] {:<40} | SPICE R_k2={:.6} (an={:.6}) C_k2={:.4} pF | <=2:{}",
            c.label,
            pt.r_ohm[0],
            an,
            pt.c_f[0] * 1e12,
            pt.r_ohm[0] <= 2.0,
        );
    }
    let sw_tt = bcg::corner_switch_of(bcg::PINNED_SWITCH_MEAS[0][4]).sw;
    eprintln!("=== #1489 BEOL MOM spread trim coverage (CORNER_SAFE_BANK, PREBIAS=500ppm) ===");
    for &ms in &MOM_SCALES {
        let cov = mom_trim_coverage(&ds[0], &CORNER_SAFE_BANK, &sw_tt, ms);
        eprintln!(
            "  MOM {:+.0}% ({:.2}x): pull=[{:.1}..{:.1}] neg_cover={:+.1} pos_cont={:+.1} resid(-500)={:+.1} open_c26={:+.1} ppm",
            100.0 * (ms - 1.0),
            ms,
            cov.min_pull_ppm,
            cov.max_pull_ppm,
            cov.neg_cover_ppm,
            cov.pos_cont_cover_ppm,
            cov.resid_m500_ppm,
            cov.open_loop_c26_shift_ppm,
        );
    }
}

/// Run or replay Part 1: 18 real BSIM-CMG switched-`C_L` coupled 8-phase corner
/// cases (`Random`, `ramp/40`, `6` waves, `2` workers).
pub fn run_real_trap_coupled(root: &Path, ledger: &Ledger, check_pins: bool) {
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    std::fs::create_dir_all(&cosim).unwrap();
    let t0 = Instant::now();
    type Prep = (Design, SwitchUnit, Vec<Block>, [[f64; 2]; 2], f64, f64, f64);
    let mut preps: [[Option<Prep>; 5]; 2] = Default::default();
    let tasks: Vec<(usize, usize)> = [0usize, 1, 2, 4]
        .into_iter()
        .flat_map(|ci| [(0, ci), (1, ci)])
        .collect();
    let next_p = Mutex::new(0usize);
    let out_p: Mutex<Vec<Option<Prep>>> = Mutex::new((0..tasks.len()).map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..2 {
            let (tasks, next_p, out_p, l, cosim, trap) =
                (&tasks, &next_p, &out_p, ledger.clone(), &cosim, &trap);
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let k = {
                        let mut g = next_p.lock().unwrap();
                        *g += 1;
                        *g - 1
                    };
                    let Some(&(pick, ci)) = tasks.get(k) else { break };
                    let cond = BOUNDING_CORNERS[ci];
                    let tb0 = Instant::now();
                    let plain = ctx_at(cosim, pick, cond);
                    let trapped = with_traps(&plain.design, om::CM);
                    let sw = tco::measure_corner_switch(
                        plain.bench.tools(),
                        &plain.bench.setup.pair.nmos,
                        tc::CONTACT_OHM_FIN,
                        plain.design.pick.vdd,
                        cond.temp,
                        Some(trap),
                    )
                    .unwrap()
                    .sw;
                    let blks =
                        recording(&l, || plain.blocks_for(cosim, &[Pattern::Random])).unwrap();
                    let (del0, kept0) = rl::block_energy(&blks[0]);
                    let vdd = plain.design.pick.vdd;
                    let ct_v2 = TICKS as f64 * (trapped.c0() + bank::C_REF) * vdd * vdd;
                    assert!((del0 / PINNED_COUPLED_BLOCK[pick][ci][0] - 1.0).abs() < 1e-5);
                    eprintln!(
                        "  PREP [{}/{}, {:.1}s] {} | {} {:>5.1}C blk ok (del0={:.4e} J kept={:.4} pt)",
                        k + 1,
                        tasks.len(),
                        tb0.elapsed().as_secs_f64(),
                        LABELS[pick],
                        cond.corner,
                        cond.temp,
                        del0,
                        100.0 * kept0 / del0,
                    );
                    out_p.lock().unwrap()[k] = Some((
                        trapped,
                        sw,
                        blks,
                        PINNED_COUPLED_U_ETA[pick][ci],
                        del0,
                        kept0,
                        ct_v2,
                    ));
                }
            }));
        }
    });
    for ((pick, ci), item) in tasks.into_iter().zip(out_p.into_inner().unwrap()) {
        preps[pick][ci] = item;
    }

    type Row = (bool, [f64; 4], [[f64; 2]; 2], [[f64; 2]; 2], f64, f64);
    let next_r = Mutex::new(0usize);
    let out_r: Mutex<Vec<Option<Row>>> =
        Mutex::new((0..REAL_TRAP_CASES.len()).map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..2 {
            let (preps, next_r, out_r, l, cosim) =
                (&preps, &next_r, &out_r, ledger.clone(), &cosim);
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let idx = {
                        let mut g = next_r.lock().unwrap();
                        *g += 1;
                        *g - 1
                    };
                    let Some(&case) = REAL_TRAP_CASES.get(idx) else {
                        break;
                    };
                    let tc0 = Instant::now();
                    let (trapped, sw, blks, u_eta, del0, kept0, ct_v2) =
                        preps[case.pick][case.corner_idx].as_ref().unwrap();
                    let bank = case.mode.bank();
                    let pre = case.mode.prebias_ppm(trapped, sw);
                    let mut cx = ctx_at(cosim, case.pick, case.cond);
                    let nmos = cx.bench.setup.pair.nmos.clone();
                    cx.design = tc::drifted_plant(trapped, 0.0, pre);
                    let ca = CapActDeck {
                        nmos: &nmos,
                        bank: &bank,
                        sw,
                        code: case.mode.code(),
                    };
                    let tag = format!("eight-phase real-{}", case.mode.tag());
                    let eight = recording(&l, || {
                        measure_cap_coupled(&cx, cosim, blks, Pattern::Random, 6, ca, &tag)
                    })
                    .unwrap();
                    let rep = ph::replaced(&eight.cycles);
                    let sus = ph::sustained(&eight.cycles);
                    let bal_rel = rep
                        .iter()
                        .zip(&sus)
                        .zip(&eight.cycles)
                        .map(|((r, s), cs)| {
                            let del = cs.iter().map(|c| c.delivered).sum::<f64>() / cs.len() as f64;
                            (r - s).abs() / del.max(1e-18)
                        })
                        .fold(0.0f64, f64::max);
                    assert!(
                        bal_rel < BALANCE_REL_MAX,
                        "case {idx} energy balance rel {bal_rel:e} >= {BALANCE_REL_MAX:e} (max_res={:.3e} J)",
                        eight.max_residual_j
                    );
                    let drs = [Drivers::Each, Drivers::Shared];
                    let eta = drs.map(|x| ph::of_rails(&cx.design, &eight.cycles, x).eta);
                    let g = ba::coupled_g(*u_eta, eta, *del0, *kept0, *ct_v2);
                    let func = eight.outcome.functional();
                    let metrics = [
                        eight.outcome.used(),
                        eight.mot_j * 1e15,
                        eight.sw_j * 1e15,
                        eight.max_vtp_v * 1e3,
                    ];
                    eprintln!(
                        "  REAL [{idx:02}/18 {:.1}s {:.1}s] {} | {} {:>5.1}C {:<13} (pre={:6.1}) | func={:<5} used={:.4} | mot={:.3} sw={:.3} fJ Vtp={:.3} mV bal={:.2e} res={:.2e} | eta={:.8?} | G={:.6?}",
                        tc0.elapsed().as_secs_f64(),
                        t0.elapsed().as_secs_f64(),
                        LABELS[case.pick],
                        case.cond.corner,
                        case.cond.temp,
                        case.mode.tag(),
                        pre,
                        func,
                        metrics[0],
                        metrics[1],
                        metrics[2],
                        metrics[3],
                        bal_rel,
                        eight.max_residual_j,
                        eta,
                        g,
                    );
                    out_r.lock().unwrap()[idx] = Some((func, metrics, eta, g, bal_rel, pre));
                }
            }));
        }
    });
    eprintln!("=== #1489 real switched-C_L coupled 8-phase summary (Random, ramp/40, 6 waves) ===");
    for (idx, row) in out_r.into_inner().unwrap().into_iter().enumerate() {
        let (func, m, eta, g, _, _) = row.unwrap();
        let c = REAL_TRAP_CASES[idx];
        let note = if PINNED_COUPLED_FUNCTIONAL[c.pick][c.corner_idx][1] {
            ""
        } else {
            " [plain FAIL]"
        };
        eprintln!(
            "  | {:02} | {} | {} {:>5.1}C | {:<13} | func={:<5} used={:.4} | mot={:.3} sw={:.3} fJ Vtp={:.3} mV | eta={:.8?} | G={:.6?}{note} |",
            idx,
            LABELS[c.pick],
            c.cond.corner,
            c.cond.temp,
            c.mode.tag(),
            func,
            m[0],
            m[1],
            m[2],
            m[3],
            eta,
            g,
        );
        if check_pins {
            assert_eq!(func, pins::PINNED_REAL_TRAP_FUNC[idx], "case {idx} func");
            assert!((m[0] - pins::PINNED_REAL_TRAP_METRICS[idx][0]).abs() < 1e-4);
            for (k, (&got, &p)) in m
                .iter()
                .zip(&pins::PINNED_REAL_TRAP_METRICS[idx])
                .enumerate()
                .skip(1)
            {
                assert!(
                    (got - p).abs() < 1e-3 * p.abs().max(1.0),
                    "case {idx} metric[{k}]: {got} vs {p}"
                );
            }
            for d in 0..2 {
                for s in 0..2 {
                    assert!((eta[d][s] - pins::PINNED_REAL_TRAP_ETA[idx][d][s]).abs() < 1e-5);
                    assert!((g[d][s] - pins::PINNED_REAL_TRAP_G[idx][d][s]).abs() < 1e-5);
                }
            }
        }
    }
}

/// Run or replay Part 2: multi-seed (`Seeded(1..=3)`) extreme bounding-corner
/// ideal-trap coupled `η` and `#142 G` (`2` workers).
pub fn run_multiseed(root: &Path, ledger: &Ledger, check_pins: bool) {
    let cosim = root.join("bank-cosim");
    std::fs::create_dir_all(&cosim).unwrap();
    let t0 = Instant::now();
    let pats = [
        Pattern::Random,
        Pattern::Seeded(SEEDS[0]),
        Pattern::Seeded(SEEDS[1]),
        Pattern::Seeded(SEEDS[2]),
    ];
    let jobs: Vec<(usize, usize)> = (0..EXTREME_CORNERS.len())
        .flat_map(|ci| [(0, ci), (1, ci)])
        .collect();
    type SeedOut = (
        [[bool; 3]; 3],
        [[f64; 5]; 3],
        [[[f64; 2]; 2]; 3],
        [[[f64; 2]; 2]; 3],
        [[[f64; 2]; 2]; 3],
    );
    let next = Mutex::new(0usize);
    let res: Mutex<Vec<Option<SeedOut>>> = Mutex::new((0..jobs.len()).map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..2 {
            let (jobs, next, res, l, cosim) = (&jobs, &next, &res, ledger.clone(), &cosim);
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let k = {
                        let mut g = next.lock().unwrap();
                        *g += 1;
                        *g - 1
                    };
                    let Some(&(pick, ci)) = jobs.get(k) else { break };
                    let cond = EXTREME_CORNERS[ci];
                    let tc0 = Instant::now();
                    let plain = ctx_at(cosim, pick, cond);
                    let mut trapped_cx = ctx_at(cosim, pick, cond);
                    trapped_cx.design = with_traps(&plain.design, om::CM);
                    // One job per call so 2 outer workers cap concurrency at 2 ngspice processes.
                    let blks: Vec<Block> = pats
                        .iter()
                        .map(|&p| recording(&l, || plain.blocks_for(cosim, &[p])).unwrap().pop().unwrap())
                        .collect();
                    let vdd = plain.design.pick.vdd;
                    let ct_v2 = TICKS as f64 * (trapped_cx.design.c0() + bank::C_REF) * vdd * vdd;
                    let drs = [Drivers::Each, Drivers::Shared];
                    let (mut funcs, mut mets, mut us, mut ts, mut gs) = (
                        [[false; 3]; 3],
                        [[0.0; 5]; 3],
                        [[[0.0; 2]; 2]; 3],
                        [[[0.0; 2]; 2]; 3],
                        [[[0.0; 2]; 2]; 3],
                    );
                    for si in 0..3 {
                        let sp = pats[si + 1];
                        let rp = recording(&l, || ph::measure(&plain, cosim, &blks, &[sp], 6)).unwrap();
                        let rt = recording(&l, || ph::measure(&trapped_cx, cosim, &blks, &[sp], 6)).unwrap();
                        let (del0, kept0) = rl::block_energy(&blks[si + 1]);
                        let u_eta = drs.map(|x| ph::of_rails(&plain.design, &rp[0].cycles, x).eta);
                        let t_eta =
                            drs.map(|x| ph::of_rails(&trapped_cx.design, &rt[0].cycles, x).eta);
                        let g = ba::coupled_g(u_eta, t_eta, del0, kept0, ct_v2);
                        funcs[si] = [
                            blks[si + 1].outcome.functional(),
                            rp[0].outcome.functional(),
                            rt[0].outcome.functional(),
                        ];
                        mets[si] = [
                            blks[si + 1].outcome.used(),
                            rp[0].outcome.used(),
                            rt[0].outcome.used(),
                            del0,
                            100.0 * kept0 / del0,
                        ];
                        (us[si], ts[si], gs[si]) = (u_eta, t_eta, g);
                        eprintln!(
                            "  MS [{:.1}s {:.1}s] {} | {} {:>5.1}C s{} func={:?} used=[{:.4},{:.4},{:.4}] G={:.6?}",
                            tc0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            LABELS[pick],
                            cond.corner,
                            cond.temp,
                            SEEDS[si],
                            funcs[si],
                            mets[si][0],
                            mets[si][1],
                            mets[si][2],
                            gs[si],
                        );
                    }
                    res.lock().unwrap()[k] = Some((funcs, mets, us, ts, gs));
                }
            }));
        }
    });
    eprintln!(
        "=== #1489 multi-seed (Seeded 1..=3) extreme bounding-corner coupled G (ideal traps, ramp/40) ==="
    );
    for ((pick, ci), item) in jobs.into_iter().zip(res.into_inner().unwrap()) {
        let (funcs, mets, us, ts, gs) = item.unwrap();
        let cond = EXTREME_CORNERS[ci];
        for si in 0..3 {
            let note = if funcs[si][1] { "" } else { " [plain FAIL]" };
            eprintln!(
                "  | {} | {} {:>5.1}C s{} | func={:?} used=[{:.4},{:.4},{:.4}] | del0={:.8e} kept={:.6}pt | u_eta={:.8?} | t_eta={:.8?} | G={:.6?}{note} |",
                LABELS[pick],
                cond.corner,
                cond.temp,
                SEEDS[si],
                funcs[si],
                mets[si][0],
                mets[si][1],
                mets[si][2],
                mets[si][3],
                mets[si][4],
                us[si],
                ts[si],
                gs[si],
            );
            if check_pins {
                assert_eq!(funcs[si], pins::PINNED_MS_FUNC[pick][ci][si]);
                let pm = pins::PINNED_MS_METRICS[pick][ci][si];
                for j in 0..3 {
                    assert!((mets[si][j] - pm[j]).abs() < 1e-4);
                }
                assert!((mets[si][3] / pm[3] - 1.0).abs() < 1e-5);
                assert!((mets[si][4] - pm[4]).abs() < 1e-5);
                for d in 0..2 {
                    for s in 0..2 {
                        assert!(
                            (us[si][d][s] - pins::PINNED_MS_U_ETA[pick][ci][si][d][s]).abs() < 1e-5
                        );
                        assert!(
                            (ts[si][d][s] - pins::PINNED_MS_T_ETA[pick][ci][si][d][s]).abs() < 1e-5
                        );
                        assert!(
                            (gs[si][d][s] - pins::PINNED_MS_G[pick][ci][si][d][s]).abs() < 1e-5
                        );
                    }
                }
            }
        }
    }
}
