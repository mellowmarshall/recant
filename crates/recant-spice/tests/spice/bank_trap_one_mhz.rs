//! The directional trim at `10 MHz` (`φ2` BSIM-CMG OSDI runs, the rail model
//! on the other 7 rails) against #486's pure-SPICE 8-rail `Code(255)` on the
//! `1 MHz` `Error::Evens` budget, and the real `1 MHz` pick (`PICKS[1]`,
//! `SRAM 0.60 V`) on `CORNER_SAFE_BANK`: `3072`-cycle `φ2` switched-`C_L`
//! runs, the 8-phase `Shape::Evens` block and `#142`'s `G` (issue #491).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, CapTrim, DEFAULT_BANK, PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::TrapCapCycle;
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, CapJobSpec, TrappedEnv};
use recant_spice::bank_trap_rails as rl;
use recant_spice::bank_trap_run::{self as tr, Trapped};
use recant_spice::bank_trap_trim::Trim;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self as vf, Cond};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
/// The steady window: cycles 2560–3071. The k = 2 amplitude rings as a
/// damped beat of about 570 cycles; the window spans about one beat.
const STEADY: usize = 512;
const SEED_BASE: u64 = 0x478;
/// At most 2 ngspice runs at once (this host's memory rule).
const WORKERS: usize = 2;
const RESIDUAL_PCT: f64 = 5.5;
const RESIDUAL_ABS_V: f64 = 6e-6;
const LOSS_FRAC: f64 = 0.035;
const LOSS_ABS_J: f64 = 5e-18;
/// The block of [`rl::block_spread`]: 4 blocks in the steady window.
const BLOCK: usize = 128;
const OLD: &str = "10MHz old +286+25%";
const DIR10: &str = "10MHz dir +286+25%";
const NEG1: &str = "1MHz -286+25%";
const POS1: &str = "1MHz +286+25% dir";

fn mv(v: &[Cx; 3]) -> String {
    v.iter()
        .map(|x| format!("{:.3}", x.abs() * 1e3))
        .collect::<Vec<_>>()
        .join("/")
}

fn g_span(base: [f64; 2], et: [f64; 2], k_e: f64, d_e: f64, extra: f64, ct_v2: f64) -> [f64; 2] {
    let l = cost::loss_per_op(k_e, d_e, et.map(|e| e - extra / ct_v2));
    [base[0] / l[0], base[1] / l[1]]
        .into_iter()
        .fold([f64::INFINITY, f64::NEG_INFINITY], |a, v| {
            [a[0].min(v), a[1].max(v)]
        })
}

/// The cases: `(env, tag, drift ppm, trim, φ2 seeds)`. Env 0 is the
/// `10 MHz` pick on `DEFAULT_BANK`, env 1 the `1 MHz` pick on
/// `CORNER_SAFE_BANK` (`DEFAULT_BANK` passes `2 Ω` at `0.60 V`).
fn cases() -> Vec<(usize, &'static str, f64, CapTrim, u64)> {
    let (b, p) = (BIAS_12_PCT, PREBIAS_PPM);
    let dir = tco::directional_trim;
    vec![
        (0, DIR10, 286.0, dir(286.0, 0.25, b, p), 3),
        (1, NEG1, -286.0, dir(-286.0, 0.25, b, 0.0), 2),
        (1, POS1, 286.0, dir(286.0, 0.25, b, p), 2),
        (1, "1MHz 0ppm bypass", 0.0, CapTrim::new(0.0, 0.0, 0.0), 1),
    ]
}

/// #486's pure-SPICE 8-rail `Code(255)` runs (stored) and every case's `φ2`.
fn specs() -> Vec<CapJobSpec> {
    let old = CapTrim::new(0.25, BIAS_12_PCT, PREBIAS_PPM);
    let mut v = Vec::new();
    for ph in 0..TICKS {
        for seed in 0..if ph == 2 { 3 } else { 1 } {
            v.push(CapJobSpec {
                env_idx: 0,
                tag: OLD,
                ph,
                ppm: 286.0,
                trim: old,
                seed,
            });
        }
    }
    for (env_idx, tag, ppm, trim, ns) in cases() {
        for seed in 0..ns {
            v.push(CapJobSpec {
                env_idx,
                tag,
                ph: 2,
                ppm,
                trim,
                seed,
            });
        }
    }
    v
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn directional_trim_and_one_mhz_switched_cap_sweeps() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b_tt = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let sw_vdd = |vdd| {
        tco::measure_corner_switch(
            b_tt.tools(),
            &b_tt.setup.pair.nmos,
            CONTACT_OHM_FIN,
            vdd,
            25.0,
            Some(STORE.as_ref()),
        )
        .unwrap()
        .sw
    };
    let plain0 = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let plain1 = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    let envs = [
        TrappedEnv::build(
            &plain0,
            COSIM.as_ref(),
            CM,
            sw_vdd(0.70),
            &DEFAULT_BANK,
            false,
        )
        .unwrap(),
        TrappedEnv::build(
            &plain1,
            COSIM.as_ref(),
            CM,
            sw_vdd(0.60),
            &CORNER_SAFE_BANK,
            false,
        )
        .unwrap(),
    ];
    let r_def1 = tco::max_act_series_r(&DEFAULT_BANK, &envs[1].sw, &envs[1].trapped).2;
    let r_safe1 = tco::max_act_series_r(&CORNER_SAFE_BANK, &envs[1].sw, &envs[1].trapped).2;
    assert!(r_def1 > 2.0 && r_safe1 <= 2.0, "{r_def1} / {r_safe1}");
    eprintln!("  1MHz 0.60V TT 25°C max Re Z_act: DEFAULT={r_def1:.3}Ω CORNER_SAFE={r_safe1:.3}Ω");

    let specs = specs();
    let done =
        tco::run_cap_jobs(&envs, &specs, CYCLES, SEED_BASE, WORKERS, STORE.as_ref()).unwrap();

    let mut fails = Vec::new();
    let mut st_out = Vec::with_capacity(specs.len());
    let mut r1 = (f64::INFINITY, f64::NEG_INFINITY);
    let mut l1 = (f64::INFINITY, f64::NEG_INFINITY);
    let mut tails = (f64::INFINITY, f64::NEG_INFINITY);
    for (sp, cy) in specs.iter().zip(&done) {
        let e = &envs[sp.env_idx];
        let code = tc::pick_code(&e.trapped, e.bank, &e.sw, sp.ppm, sp.trim);
        let act = CapAct::new(e.bank, &e.sw, code);
        let pl = tc::drifted_plant(&e.trapped, sp.ppm, sp.trim.prebias_ppm);
        let tcy: Vec<_> = cy.iter().map(TrapCapCycle::as_trap_cycle).collect();
        let st = rl::steady(&tcy, STEADY);
        // printed, not bounded: the beat's swing inside the window
        let (lo, hi) = rl::block_spread(&tcy, STEADY, BLOCK);
        tails = (tails.0.min(lo), tails.1.max(hi));
        let (mv_raw, gm) = e.model_phasors(&pl, act, sp.ph);
        for (q, gm_q) in gm.iter().enumerate() {
            let dp = 100.0 * (st.mean[q].abs() / gm_q.abs() - 1.0);
            if sp.env_idx == 1 && gm_q.abs() >= 5e-5 {
                r1 = (r1.0.min(dp), r1.1.max(dp));
            }
            if dp.abs() > RESIDUAL_PCT && (st.mean[q].abs() - gm_q.abs()).abs() > RESIDUAL_ABS_V {
                fails.push(format!(
                    "{} φ{} s{} q={q}: {dp:+.2}%",
                    sp.tag, sp.ph, sp.seed
                ));
            }
        }
        let (mot_j, sw_j) = rl::steady_cap_loss(cy, STEADY);
        let (mod_mot, mod_sw) = tc::trap_cap_loss(&e.trapped, &pl, act, mv_raw);
        if sp.env_idx == 1 {
            let lp = 100.0 * ((mot_j + sw_j) / (mod_mot + mod_sw) - 1.0);
            l1 = (l1.0.min(lp), l1.1.max(lp));
        }
        let bad_mot =
            (mot_j / mod_mot - 1.0).abs() > LOSS_FRAC && (mot_j - mod_mot).abs() > LOSS_ABS_J;
        let bad_sw = (sw_j / mod_sw - 1.0).abs() > LOSS_FRAC && (sw_j - mod_sw).abs() > LOSS_ABS_J;
        if cy.len() != CYCLES || bad_mot || bad_sw {
            fails.push(format!("{} φ{} s{} loss mismatch", sp.tag, sp.ph, sp.seed));
        }
        if sp.ph == 2 && sp.seed == 0 {
            eprintln!(
                "  tran {:<22} ({code:?}): SPICE={} (worst {} at {}) mV | mot={:.3}({:.3}) sw={:.3}({:.3}) fJ",
                sp.tag,
                mv(&st.mean),
                mv(&st.worst),
                st.at,
                mot_j * 1e15,
                mod_mot * 1e15,
                sw_j * 1e15,
                mod_sw * 1e15
            );
        }
        st_out.push((st, mot_j + sw_j));
    }
    // the PR's error bars at 1 MHz: rail_y_cap within −1.34 .. +3.14 %, the
    // loss model within −0.57 .. −0.25 % of SPICE
    if r1.0 < -1.5 || r1.1 > 3.3 || l1.0 < -0.7 || l1.1 > -0.15 {
        fails.push(format!("1 MHz model error bars widened: {r1:?} {l1:?}"));
    }
    eprintln!(
        "  1MHz φ2 residuals [model]: |V|>=50µV [{:+.2}%, {:+.2}%], mot+sw loss [{:+.2}%, {:+.2}%]; 128-cycle block k=2 means vs the window mean over all runs [{:+.4}, {:+.4}]",
        r1.0, r1.1, l1.0, l1.1, tails.0, tails.1
    );

    let phi2 = |ei: usize, tag: &str, worst: bool| -> [Cx; 3] {
        let vs: Vec<[Cx; 3]> = specs
            .iter()
            .zip(&st_out)
            .filter(|(s, _)| s.env_idx == ei && s.tag == tag && s.ph == 2)
            .map(|(_, (st, _))| if worst { st.worst } else { st.mean })
            .collect();
        rl::largest(&vs)
    };
    let case = |tag: &str| cases().into_iter().find(|c| c.1 == tag).unwrap();
    // the rail model on every rail, φ2's SPICE vector (largest k = 2 over
    // its seeds) in place of φ2
    let mixed = |ei: usize, tag: &str, ppm: f64, trim: CapTrim, worst: bool| {
        let e = &envs[ei];
        let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
        let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
        let mut es = e.model_evens(&pl, CapAct::new(e.bank, &e.sw, code));
        es[2] = be::even_of(phi2(ei, tag, worst), e.trapped.pick.vdd);
        es
    };
    let of_case = |tag: &str, worst: bool| {
        let (ei, _, ppm, trim, _) = case(tag);
        mixed(ei, tag, ppm, trim, worst)
    };
    let old_trim = CapTrim::new(0.25, BIAS_12_PCT, PREBIAS_PPM);
    let full_old = |worst: bool| -> [Even; TICKS] {
        std::array::from_fn(|p| {
            let vs: Vec<[Cx; 3]> = specs
                .iter()
                .zip(&st_out)
                .filter(|(s, _)| s.tag == OLD && s.ph == p)
                .map(|(_, (st, _))| if worst { st.worst } else { st.mean })
                .collect();
            be::even_of(rl::largest(&vs), envs[0].trapped.pick.vdd)
        })
    };
    let (es_old_m, es_old_w) = (full_old(false), full_old(true));
    let es_old_mix = mixed(0, OLD, 286.0, old_trim, false);
    let (es_dir_m, es_dir_w) = (of_case(DIR10, false), of_case(DIR10, true));
    let (es_1m_m, es_1m_w) = (of_case(NEG1, false), of_case(NEG1, true));
    let (es_1p_m, es_1p_w) = (of_case(POS1, false), of_case(POS1, true));

    let (b, p) = (BIAS_12_PCT, PREBIAS_PPM);
    let e0 = &envs[0];
    let c585 = tc::pick_code(
        &e0.trapped,
        e0.bank,
        &e0.sw,
        286.0,
        CapTrim::new(0.25, b, 585.0),
    );
    let es_pre585 = e0.model_evens(
        &tc::drifted_plant(&e0.trapped, 286.0, 585.0),
        CapAct::new(e0.bank, &e0.sw, c585),
    );
    // the pre-biased bank under the directional trim at every drift, by
    // the rail model on all 8 rails
    let dir_es_0: Vec<[Even; TICKS]> = [
        (0.0, 0.0),
        (-286.0, 0.25),
        (-286.0, -0.25),
        (286.0, -0.25),
        (286.0, 0.25),
    ]
    .into_iter()
    .map(|(ppm, err)| {
        let trm = tco::directional_trim(ppm, err, b, p);
        let code = tc::pick_code(&e0.trapped, e0.bank, &e0.sw, ppm, trm);
        e0.model_evens(
            &tc::drifted_plant(&e0.trapped, ppm, p),
            CapAct::new(e0.bank, &e0.sw, code),
        )
    })
    .collect();

    let mut bj = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        for es in [
            &es_old_m,
            &es_old_w,
            &es_old_mix,
            &es_dir_m,
            &es_dir_w,
            &es_1m_m,
            &es_1m_w,
            &es_1p_m,
            &es_1p_w,
            &es_pre585,
        ]
        .into_iter()
        .chain(dir_es_0.iter())
        {
            for a in 0..TICKS {
                bj.push((ramp, Some(Error::Evens(rl::rot_evens(es, a)))));
            }
        }
    }
    let pts: Vec<_> = bj
        .chunks(WORKERS)
        .flat_map(|ch| bm::measure_jobs(&tools, MARGIN.as_ref(), ch).unwrap())
        .collect();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());
    let max_ev = |es: &[Even; TICKS], ri: usize| -> f64 {
        (0..TICKS)
            .map(|a| {
                bm::rise(&pts, RAMPS[ri], Error::Evens(rl::rot_evens(es, a))).unwrap() / two[ri]
            })
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let fails_1m = [
        ("old Code(255) pure-SPICE mean", max_ev(&es_old_m, 1)),
        ("old Code(255) pure-SPICE worst-k2", max_ev(&es_old_w, 1)),
        ("old Code(255) φ2 SPICE + model", max_ev(&es_old_mix, 1)),
        ("pre-bias 585 ppm [model]", max_ev(&es_pre585, 1)),
    ];
    for (lbl, r) in fails_1m {
        eprintln!("  paired failure on the 1MHz ramp: {lbl:<34} {r:+.3}×");
        assert!(r > 0.34, "{lbl}: {r}");
    }
    for (lbl, es) in [
        ("10MHz dir +286+25% mean", &es_dir_m),
        ("10MHz dir +286+25% worst-k2", &es_dir_w),
        ("1MHz -286+25% mean", &es_1m_m),
        ("1MHz -286+25% worst-k2", &es_1m_w),
        ("1MHz +286+25% dir mean", &es_1p_m),
        ("1MHz +286+25% dir worst-k2", &es_1p_w),
    ] {
        let (r0, r1) = (max_ev(es, 0), max_ev(es, 1));
        eprintln!("  Evens budget {lbl:<28}: 10MHz ramp={r0:+.3}× 1MHz ramp={r1:+.3}×");
        assert!(r0 < 0.34 && r1 < 0.34, "{lbl}: {r0}/{r1}");
    }
    for es in &dir_es_0 {
        assert!(max_ev(es, 0) < 0.34 && max_ev(es, 1) < 0.34);
    }

    // G: #486's construction; the extra loss is the case's 8-rail loss less
    // the 0 ppm ideal traps' loss (SPICE at 10 MHz from #486's stored runs,
    // the rail model at 1 MHz), φ2 from SPICE and 7 rails from the model
    let mut g_lo = [[f64::INFINITY; 2]; 2];
    for (ei, sets) in [
        (0usize, [(DIR10, false), (DIR10, true)]),
        (1, [(NEG1, false), (POS1, false)]),
    ] {
        let e = &envs[ei];
        let (vdd, tau) = (e.trapped.pick.vdd, e.ctx.stage.tau);
        let ideal_mod = |r: &recant_spice::bank_cosim_coupled::Banked| {
            let v = EVENS.map(|k| {
                be::voltage(
                    be::rail_y(&e.trapped, &r.split, tau, &[], k),
                    r.split.replicas,
                    e.mi[r.ph][k],
                )
            });
            let ts: Vec<_> = e
                .trapped
                .res
                .iter()
                .filter(|x| x.k % 2 == 0)
                .copied()
                .collect();
            be::trap_cost(&e.trapped, &ts, v).1
        };
        let base_mod: f64 = e.rails_t.iter().map(ideal_mod).sum();
        let base = if ei == 0 {
            let sp: f64 = (0..TICKS)
                .map(|p| {
                    (0..3u64)
                        .map(|seed| {
                            let r = Trapped {
                                tools: e.ctx.bench.tools(),
                                temp: e.ctx.bench.setup.temp,
                                design: &e.trapped,
                                timing: &e.ctx.timing,
                                ph: p,
                                split: &e.reduced[p],
                                source: &e.sources[p],
                                trim: Some(Trim {
                                    err: READING_ERROR,
                                    rs: 0.0,
                                }),
                            };
                            let seq = tr::order(e.sources[p].len(), CYCLES, 0x426 + seed);
                            let cy = tr::run(&r, 0.0, &seq, STORE.as_ref()).unwrap();
                            rl::steady_trap_loss(&cy, STEADY)
                        })
                        .sum::<f64>()
                        / 3.0
                })
                .sum();
            eprintln!(
                "  10MHz 0ppm ideal-trap 8-rail loss: SPICE={:.3} model={:.3} fJ",
                sp * 1e15,
                base_mod * 1e15
            );
            sp
        } else {
            base_mod
        };
        let mut tc_ctx = Ctx::new(&tools, COSIM.as_ref(), ei).unwrap();
        tc_ctx.design = e.trapped.clone();
        let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
        let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
        let rt = ph::measure(&tc_ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
        let ess = sets.map(|(tag, worst)| of_case(tag, worst));
        let timings = ess.map(|es| e.ctx.timing.with_shape(Shape::Evens(e.trapped.bank, es)));
        let ev_b = e
            .ctx
            .blocks_at(COSIM.as_ref(), Pattern::Random, &timings)
            .unwrap();
        let ct_v2 = TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd;
        let eta = |d, cy, dr| ph::of_rails(d, cy, dr).eta;
        let be_l = cost::loss_per_op(
            e.kept0,
            e.del0,
            eta(&e.ctx.design, &rp[0].cycles, Drivers::Each),
        );
        let bs_l = cost::loss_per_op(
            e.kept0,
            e.del0,
            eta(&e.ctx.design, &rp[0].cycles, Drivers::Shared),
        );
        let et_e = eta(&e.trapped, &rt[0].cycles, Drivers::Each);
        let et_s = eta(&e.trapped, &rt[0].cycles, Drivers::Shared);
        // replay check: #398's trapped coupled decks at this pick (10 MHz:
        // the η #486 quotes; 1 MHz: the η beside the 1 MHz G)
        let want = [
            [[0.97477, 0.98632], [0.98387, 0.98859]],
            [[0.97262, 0.98437], [0.97978, 0.98616]],
        ][ei];
        eprintln!("  η trapped pick {ei}: Each {et_e:.5?} Shared {et_s:.5?}");
        for (got, w) in [et_e, et_s].iter().zip(want) {
            assert!(
                (0..2).all(|i| (got[i] - w[i]).abs() <= 5e-6),
                "η {got:?} vs {w:?}"
            );
        }
        for ((tag, worst), blk) in sets.iter().zip(&ev_b) {
            assert!(blk.outcome.functional(), "{tag} block failed");
            let (_, _, ppm, trim, _) = case(tag);
            let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
            let act = CapAct::new(e.bank, &e.sw, code);
            let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
            let sp2 = specs
                .iter()
                .zip(&st_out)
                .filter(|(s, _)| s.env_idx == ei && s.tag == *tag)
                .map(|(_, &(_, l))| l)
                .collect::<Vec<_>>();
            let loss8: f64 = (0..TICKS)
                .map(|p| {
                    if p == 2 {
                        sp2.iter().sum::<f64>() / sp2.len() as f64
                    } else {
                        let (v, _) = e.model_phasors(&pl, act, p);
                        let (m, s) = tc::trap_cap_loss(&e.trapped, &pl, act, v);
                        m + s
                    }
                })
                .sum();
            let extra = loss8 - base;
            let (db, kb) = rl::block_energy(blk);
            let ge = g_span(be_l, et_e, kb, db, extra, ct_v2);
            let gs = g_span(bs_l, et_s, kb, db, extra, ct_v2);
            g_lo[ei] = [g_lo[ei][0].min(ge[0]), g_lo[ei][1].min(gs[0])];
            eprintln!(
                "  block {tag:<20} {}: Δkept/D={:+.3}pt Δloss={:+.3}fJ G_Each=×{:.3}–{:.3} G_Shared=×{:.3}–{:.3}",
                if *worst { "worst-k2" } else { "mean    " },
                100.0 * (kb - e.kept0) / e.del0,
                extra * 1e15,
                ge[0],
                ge[1],
                gs[0],
                gs[1]
            );
        }
    }
    // #486's pure-SPICE block G at 10 MHz: ×0.941 Each / ×0.932 Shared lowest
    assert!(g_lo[0][0] >= 0.94 && g_lo[0][1] >= 0.93, "{g_lo:?}");
    // 1 MHz: ×0.963 Each / ×0.960 Shared lowest (the ideal-trap base from
    // the rail model, which reads +0.30 % over SPICE at 10 MHz)
    assert!(g_lo[1][0] >= 0.96 && g_lo[1][1] >= 0.955, "{g_lo:?}");

    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
