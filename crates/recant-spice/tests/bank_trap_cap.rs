//! Physical switched series-capacitance (`C_L`) trap-trim actuator and `+12 %`
//! intentional reading bias on the ASAP7 SPICE trap deck (issue #478;
//! `src/bank_trap_cap.rs`, `src/bank_trap_cap_run.rs`).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx, Design};
use recant_spice::bank_cosim::{Pattern, Split, mean_current};
use recant_spice::bank_cosim_jobs::{Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, CapCode, CapTrim, DEFAULT_BANK, PREBIAS_PPM,
    SwitchUnit,
};
use recant_spice::bank_trap_cap_run::{self as tcr, CapTrapped, TrapCapCycle};
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::bank_trap_run as tr;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self as vf, Cond};
use std::sync::Mutex;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
const SEEDS: u64 = 3;
const SEED_BASE: u64 = 0x478;
const WORKERS: usize = 18;
const RESIDUAL_PCT: f64 = 5.0;
const LOSS_FRAC: f64 = 0.03;
type Got = Result<Vec<TrapCapCycle>, String>;

/// `(label, rail_ph, drift_ppm, err, bias, prebias_ppm)`
const B: f64 = BIAS_12_PCT;
const P: f64 = PREBIAS_PPM;
const CASES: [(&str, usize, f64, f64, f64, f64); 13] = [
    ("0 ppm, bypass", 2, 0.0, 0.0, 0.0, 0.0),
    ("-286 ppm, err 0%, bias 0%", 2, -286.0, 0.0, 0.0, 0.0),
    ("-286 ppm, err +25%, bias 0%", 2, -286.0, 0.25, 0.0, 0.0),
    ("-286 ppm, err -25%, bias 0%", 2, -286.0, -0.25, 0.0, 0.0),
    ("-286 ppm, err 0%, bias +12%", 2, -286.0, 0.0, B, 0.0),
    ("-286 ppm, err +25%, bias +12%", 2, -286.0, 0.25, B, 0.0),
    ("-286 ppm, err -25%, bias +12%", 2, -286.0, -0.25, B, 0.0),
    ("+286 ppm, un-prebiased (clamped)", 2, 286.0, 0.0, 0.0, 0.0),
    ("0 ppm, prebias 500 ppm", 2, 0.0, 0.0, 0.0, P),
    (
        "+286 ppm, prebias 500 ppm, err -25%",
        2,
        286.0,
        -0.25,
        0.0,
        P,
    ),
    (
        "+286 ppm, prebias 500 ppm, err +25%, bias +12%",
        2,
        286.0,
        0.25,
        B,
        P,
    ),
    (
        "-286 ppm, err +25%, bias +12% (φ1)",
        1,
        -286.0,
        0.25,
        B,
        0.0,
    ),
    (
        "-286 ppm, err -25%, bias +12% (φ1)",
        1,
        -286.0,
        -0.25,
        B,
        0.0,
    ),
];

fn mv(v: &[Cx; 3]) -> String {
    v.iter()
        .map(|x| format!("{:.3}", x.abs() * 1e3))
        .collect::<Vec<_>>()
        .join(" / ")
}

fn model_v(plant: &Design, s: &Split, tau: f64, act: CapAct<'_>, mi: &[Cx]) -> [Cx; 3] {
    EVENS.map(|k| be::voltage(tc::rail_y_cap(plant, s, tau, act, k), s.replicas, mi[k]))
}

fn pwl_scaled(v: [Cx; 3]) -> [Cx; 3] {
    [0, 1, 2].map(|q| v[q].scale(tr::pwl_gain(EVENS[q])))
}

fn characterize(plain: &Ctx, tools: &std::path::Path) -> SwitchUnit {
    let (bt, vdd, temp) = (
        plain.bench.tools(),
        plain.design.pick.vdd,
        plain.bench.setup.temp,
    );
    let sw = tc::measure_switch(
        bt,
        &plain.bench.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        temp,
        Some(STORE.as_ref()),
    )
    .unwrap();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let lvt = vf::bench(tools, &mut cache, Flavor::Lvt, Cond::TYPICAL).unwrap();
    let sw_l = tc::measure_switch(
        bt,
        &lvt.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        temp,
        Some(STORE.as_ref()),
    )
    .unwrap();
    let (rs, cs, cos, gs) = (
        sw.r_on_fin,
        sw.c_on_fin * 1e18,
        sw.c_off_fin * 1e18,
        sw.g_off_fin * 1e9,
    );
    let (rl_v, cl, col, gl) = (
        sw_l.r_on_fin,
        sw_l.c_on_fin * 1e18,
        sw_l.c_off_fin * 1e18,
        sw_l.g_off_fin * 1e9,
    );
    eprintln!(
        "    switch (0.70 V, 25 °C): SRAM R_on={rs:.1} Ω·fin C_on={cs:.2} aF C_off={cos:.2} aF G_off={gs:.4} nS | LVT R_on={rl_v:.1} Ω·fin C_on={cl:.2} aF C_off={col:.2} aF G_off={gl:.4} nS"
    );
    sw
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn switched_series_cap_actuator_and_twelve_percent_bias() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let sw = characterize(&plain, &tools);
    let d = &trapped.design;

    let mut max_rs = 0.0_f64;
    for &k in &EVENS {
        for code in
            std::iter::once(CapCode::Bypass).chain((0..=DEFAULT_BANK.max_code()).map(CapCode::Code))
        {
            let rs = tc::act_series_r(CapAct::new(&DEFAULT_BANK, &sw, code), d.w(k));
            assert!(rs > 0.0 && rs <= 2.0, "k={k} {code:?}: rs={rs}");
            max_rs = max_rs.max(rs);
        }
    }
    let c357 = tc::pick_code(d, &DEFAULT_BANK, &sw, -286.0, CapTrim::new(0.25, 0.0, 0.0));
    let c400 = tc::pick_code(
        d,
        &DEFAULT_BANK,
        &sw,
        -286.0,
        CapTrim::new(0.25, BIAS_12_PCT, 0.0),
    );
    let (a357, a400) = (
        tc::estimate_area(&DEFAULT_BANK, c357),
        tc::estimate_area(&DEFAULT_BANK, c400),
    );
    let pl_286 = tc::drifted_plant(d, -286.0, 0.0);
    let odd_dc: Vec<String> = d
        .bank
        .harmonics()
        .map(|k| {
            let df = tc::odd_cap_delta(d, &pl_286, CapAct::new(&DEFAULT_BANK, &sw, c400), k) * 1e15;
            format!("k={k}:{df:+.3} fF")
        })
        .collect();
    let (ce357, ce400, ci_nf) = (
        a357.c_engaged_total * 1e9,
        a400.c_engaged_total * 1e9,
        a400.c_installed_total * 1e9,
    );
    let (sw_a, me357, me400, mi_a, st_a) = (
        a400.switch_mm2,
        a357.mom_engaged_mm2,
        a400.mom_engaged_mm2,
        a400.mom_installed_mm2,
        a400.stacked_installed_mm2,
    );
    eprintln!(
        "    actuator: max Re(Z_act)={max_rs:.3} Ω; engaged C_L={ce357:.3} nF ({c357:?}) / {ce400:.3} nF ({c400:?}), installed={ci_nf:.3} nF; area [I]: sw={sw_a:.4} mm², MOM eng={me357:.3}/{me400:.3} mm², MOM inst={mi_a:.3} mm², stacked inst={st_a:.3} mm²; odd ΔC: {oj}",
        oj = odd_dc.join(", ")
    );

    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let base_block = block_of(&blocks, Pattern::Random);
    let ((del0, kept0), del_by_rail) =
        (rl::block_energy(base_block), rl::rail_delivered(base_block));
    let (tau, vdd) = (plain.stage.tau, d.pick.vdd);
    let rails_t = ph::rails(d, &blocks, Pattern::Random, tau).unwrap();
    let reduced: Vec<Split> = rails_t.iter().map(|r| tr::reduced(&r.split)).collect();
    let sources: Vec<Vec<[Cx; 3]>> = rails_t
        .iter()
        .map(|r| {
            base_block.rails[r.ph]
                .iter()
                .map(|c| EVENS.map(|k| c.i[k].scale(r.split.replicas as f64)))
                .collect()
        })
        .collect();
    let mi: Vec<Vec<Cx>> = rails_t
        .iter()
        .map(|r| mean_current(&base_block.rails[r.ph]))
        .collect();

    let jobs: Vec<(usize, u64)> = (0..CASES.len())
        .flat_map(|ci| (0..SEEDS).map(move |s| (ci, s)))
        .collect();
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Got>>> = Mutex::new(jobs.iter().map(|_| None).collect());
    let (bt, nmos, temp, timing) = (
        trapped.bench.tools(),
        &trapped.bench.setup.pair.nmos,
        trapped.bench.setup.temp,
        &trapped.timing,
    );
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (jobs, next, done, sources, reduced, sw_ref) =
                (&jobs, &next, &done, &sources, &reduced, &sw);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let idx = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    let Some(&(ci, seed)) = jobs.get(idx) else {
                        break;
                    };
                    let (label, ph, ppm, err, bias, pre) = CASES[ci];
                    let r = CapTrapped {
                        tools: bt,
                        nmos,
                        sw: sw_ref,
                        temp,
                        design: d,
                        timing,
                        ph,
                        split: &reduced[ph],
                        source: &sources[ph],
                        bank: &DEFAULT_BANK,
                        trim: CapTrim::new(err, bias, pre),
                    };
                    let got = tcr::run(
                        &r,
                        Cond::TYPICAL,
                        ppm,
                        &tr::order(sources[ph].len(), CYCLES, SEED_BASE + seed),
                        STORE.as_ref(),
                    );
                    eprintln!(
                        "    done: φ{ph} {label} seed {seed}: {len:?}",
                        len = got.as_ref().map(Vec::len)
                    );
                    done.lock().unwrap()[idx] = Some(got);
                }
            }));
        }
    });
    let done: Vec<Vec<TrapCapCycle>> = done
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.unwrap().unwrap())
        .collect();

    let mut fails = Vec::new();
    let pct = |a: &[Cx; 3], b: &[Cx; 3]| [0, 1, 2].map(|q| 100.0 * (a[q].abs() / b[q].abs() - 1.0));
    let mut st: Vec<Vec<Steady>> = vec![Vec::new(); CASES.len()];
    for (&(ci, seed), cy) in jobs.iter().zip(&done) {
        let (label, ph, ppm, err, bias, pre) = CASES[ci];
        let code = tc::pick_code(d, &DEFAULT_BANK, &sw, ppm, CapTrim::new(err, bias, pre));
        let (act, pl) = (
            CapAct::new(&DEFAULT_BANK, &sw, code),
            tc::drifted_plant(d, ppm, pre),
        );
        let det2 = tc::residual_detune_ppm(d, &pl, act, 2);
        let s = rl::steady(
            &cy.iter()
                .map(TrapCapCycle::as_trap_cycle)
                .collect::<Vec<_>>(),
            STEADY,
        );
        let mv_raw = model_v(&pl, &rails_t[ph].split, tau, act, &mi[ph]);
        let gm = pwl_scaled(mv_raw);
        let dp = pct(&s.mean, &gm);
        let tail = &cy[cy.len() - STEADY..];
        let mot_j = tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / STEADY as f64;
        let sw_j = tail
            .iter()
            .map(|y| y.sw_loss.iter().sum::<f64>())
            .sum::<f64>()
            / STEADY as f64;
        let (mod_mot, mod_sw) = tc::trap_cap_loss(d, &pl, act, mv_raw);
        let (m_str, gm_str, w_str) = (mv(&s.mean), mv(&gm), mv(&s.worst));
        let (mot_f, sw_f, mm_f, ms_f) = (mot_j * 1e15, sw_j * 1e15, mod_mot * 1e15, mod_sw * 1e15);
        eprintln!(
            "φ{ph} {label} seed {seed} ({code:?}, Δf₂={det2:+.1} ppm): mean {m_str} vs model {gm_str} mV ({dp:+.2?}%), worst k=2 {w_str} mV; mot {mot_f:.3} (mod {mm_f:.3}) sw {sw_f:.3} (mod {ms_f:.3}) fJ"
        );
        if cy.len() != CYCLES || dp.iter().any(|x| x.abs() > RESIDUAL_PCT) {
            fails.push(format!(
                "φ{ph} {label} seed {seed}: residual {dp:?} > {RESIDUAL_PCT}%"
            ));
        }
        if ((mot_j + sw_j) / (mod_mot + mod_sw) - 1.0).abs() > LOSS_FRAC
            || (mot_j / mod_mot - 1.0).abs() > LOSS_FRAC
            || (sw_j / mod_sw - 1.0).abs() > LOSS_FRAC
        {
            fails.push(format!(
                "φ{ph} {label} seed {seed}: loss mismatch {mot_f}+{sw_f} vs {mm_f}+{ms_f}"
            ));
        }
        st[ci].push(s);
    }

    let mean_v2 =
        |ci: usize| rl::largest(&st[ci].iter().map(|x| x.mean).collect::<Vec<_>>())[0].abs();
    if !(mean_v2(4) < mean_v2(1) && mean_v2(5).max(mean_v2(6)) < mean_v2(2).max(mean_v2(3))) {
        fails.push("SPICE |V_2| not lowered by +12% reading bias".into());
    }
    if !(mean_v2(9) < 0.65 * mean_v2(7) && mean_v2(10) < 0.85 * mean_v2(7)) {
        fails.push("500 ppm pre-bias did not lower +286 ppm |V_2|".into());
    }

    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    let mut ev_sets: Vec<[Even; TICKS]> = Vec::new();
    for ci in 0..CASES.len() {
        let (_, ph_sp, ppm, err, bias, pre) = CASES[ci];
        let act = CapAct::new(
            &DEFAULT_BANK,
            &sw,
            tc::pick_code(d, &DEFAULT_BANK, &sw, ppm, CapTrim::new(err, bias, pre)),
        );
        let pl = tc::drifted_plant(d, ppm, pre);
        let mean_sp = rl::largest(&st[ci].iter().map(|x| x.mean).collect::<Vec<_>>());
        let wrst_sp = rl::largest(&st[ci].iter().map(|x| x.worst).collect::<Vec<_>>());
        let es: [Even; TICKS] = std::array::from_fn(|p| {
            let v = if p == ph_sp {
                mean_sp
            } else {
                pwl_scaled(model_v(&pl, &rails_t[p].split, tau, act, &mi[p]))
            };
            be::even_of(v, vdd)
        });
        ev_sets.push(es);
        for ramp in RAMPS {
            bj.extend([
                (ramp, None),
                (ramp, Some(Error::None)),
                (ramp, Some(Error::Phase(3, 2.0))),
                (ramp, Some(Error::Even(be::even_of(mean_sp, vdd)))),
                (ramp, Some(Error::Even(be::even_of(wrst_sp, vdd)))),
            ]);
            if ramp == RAMPS[0] {
                bj.extend((0..TICKS).map(|a| (ramp, Some(Error::Evens(rl::rot_evens(&es, a))))));
            }
        }
    }
    bj.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    bj.dedup();
    let pts: Vec<bm::Point> = bj
        .chunks(WORKERS)
        .flat_map(|ch| bm::measure_jobs(&tools, MARGIN.as_ref(), ch).unwrap())
        .collect();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());

    let ev_timings: Vec<_> = ev_sets
        .iter()
        .map(|&es| plain.timing.with_shape(Shape::Evens(d.bank, es)))
        .collect();
    let ev_blocks = plain
        .blocks_at(COSIM.as_ref(), Pattern::Random, &ev_timings)
        .unwrap();
    let runs_p = ph::measure(&plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(&trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
    let ideal_base_loss: f64 = rails_t
        .iter()
        .map(|r| {
            let v = EVENS.map(|k| {
                be::voltage(
                    be::rail_y(d, &r.split, tau, &[], k),
                    r.split.replicas,
                    mi[r.ph][k],
                )
            });
            let ts: Vec<_> = d.res.iter().filter(|x| x.k % 2 == 0).copied().collect();
            be::trap_cost(d, &ts, v).1
        })
        .sum();

    eprintln!(
        "\n| case | code | SPICE mean / worst k=2 (mV) | 10 MHz (×2°) | 1 MHz (×2°) | 8-rail Δloss (fJ) | G Each (φ2 [I] / cell-Evens [I] / block-Evens) | G Shared (φ2 [I] / cell-Evens [I] / block-Evens) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    let (ep_e, et_e) = (
        ph::of_rails(&plain.design, &runs_p[0].cycles, Drivers::Each).eta,
        ph::of_rails(d, &runs_t[0].cycles, Drivers::Each).eta,
    );
    let (ep_s, et_s) = (
        ph::of_rails(&plain.design, &runs_p[0].cycles, Drivers::Shared).eta,
        ph::of_rails(d, &runs_t[0].cycles, Drivers::Shared).eta,
    );
    let (base_e, base_s) = (
        cost::loss_per_op(kept0, del0, ep_e),
        cost::loss_per_op(kept0, del0, ep_s),
    );

    for ci in 0..CASES.len() {
        let (label, ph_sp, ppm, err, bias, pre) = CASES[ci];
        let trim = CapTrim::new(err, bias, pre);
        let code = tc::pick_code(d, &DEFAULT_BANK, &sw, ppm, trim);
        let (act, pl) = (
            CapAct::new(&DEFAULT_BANK, &sw, code),
            tc::drifted_plant(d, ppm, pre),
        );
        let mean_sp = rl::largest(&st[ci].iter().map(|x| x.mean).collect::<Vec<_>>());
        let wrst_sp = rl::largest(&st[ci].iter().map(|x| x.worst).collect::<Vec<_>>());
        let rm =
            RAMPS.map(|rp| bm::rise(&pts, rp, Error::Even(be::even_of(mean_sp, vdd))).unwrap());
        let rw =
            RAMPS.map(|rp| bm::rise(&pts, rp, Error::Even(be::even_of(wrst_sp, vdd))).unwrap());
        let r_ev: [f64; TICKS] = std::array::from_fn(|a| {
            bm::rise(&pts, RAMPS[0], Error::Evens(rl::rot_evens(&ev_sets[ci], a))).unwrap()
        });
        let (_, ev_cl) = rl::delivered_share(&r_ev, &del_by_rail);
        let (mot8, sw8) = rails_t.iter().fold((0.0, 0.0), |acc, r| {
            let (pm, ps) =
                tc::trap_cap_loss(d, &pl, act, model_v(&pl, &r.split, tau, act, &mi[r.ph]));
            (acc.0 + pm, acc.1 + ps)
        });
        let extra = (mot8 + sw8) - ideal_base_loss;
        let (del_b, kept_b) = rl::block_energy(&ev_blocks[ci]);
        let g_span = |base: [f64; 2], et: [f64; 2], k_e: f64, d_e: f64| -> [f64; 2] {
            let l = cost::loss_per_op(k_e, d_e, et.map(|e| e - extra / ct_v2));
            let a = [base[0] / l[0], base[1] / l[1]];
            [a[0].min(a[1]), a[0].max(a[1])]
        };
        let (ge_m, ge_w, ge_ev, ge_b) = (
            g_span(base_e, et_e, kept0 + rm[0].max(0.0) * del0, del0),
            g_span(base_e, et_e, kept0 + rw[0].max(0.0) * del0, del0),
            g_span(base_e, et_e, kept0 + ev_cl * del0, del0),
            g_span(base_e, et_e, kept_b, del_b),
        );
        let (gs_m, gs_w, gs_ev, gs_b) = (
            g_span(base_s, et_s, kept0 + rm[0].max(0.0) * del0, del0),
            g_span(base_s, et_s, kept0 + rw[0].max(0.0) * del0, del0),
            g_span(base_s, et_s, kept0 + ev_cl * del0, del0),
            g_span(base_s, et_s, kept_b, del_b),
        );
        if !ev_blocks[ci].outcome.functional() {
            fails.push(format!("φ{ph_sp} {label}: 8-phase block failed"));
        }
        let in_budget = rl::within(rm[0], two[0])
            && rl::within(rw[0], two[0])
            && rl::within(rm[1], two[1])
            && rl::within(rw[1], two[1]);
        if ci == 7 && in_budget {
            fails.push("un-prebiased +286 ppm clamp stayed inside 0.34× budget".into());
        } else if ci != 7 && !in_budget {
            fails.push(format!("φ{ph_sp} {label}: over 0.34× even budget"));
        }
        let (m_s, w_s) = (mv(&mean_sp), mv(&wrst_sp));
        let (rm0x, rw0x, rm1x, rw1x) = (
            rm[0] / two[0],
            rw[0] / two[0],
            rm[1] / two[1],
            rw[1] / two[1],
        );
        let (ex_fj, sw8_fj) = (extra * 1e15, sw8 * 1e15);
        let (gem0, gem1, gew0, gee0, gee1, geb0, geb1) = (
            ge_m[0], ge_m[1], ge_w[0], ge_ev[0], ge_ev[1], ge_b[0], ge_b[1],
        );
        let (gsm0, gsm1, gsw0, gse0, gse1, gsb0, gsb1) = (
            gs_m[0], gs_m[1], gs_w[0], gs_ev[0], gs_ev[1], gs_b[0], gs_b[1],
        );
        eprintln!(
            "| φ{ph_sp} {label} | {code:?} | {m_s} / {w_s} | {rm0x:+.2}×/{rw0x:+.2}× | {rm1x:+.2}×/{rw1x:+.2}× | {ex_fj:+.2} (sw {sw8_fj:.2}) | ×{gem0:.3}–{gem1:.3} (w {gew0:.3}) / ×{gee0:.3}–{gee1:.3} / ×{geb0:.3}–{geb1:.3} | ×{gsm0:.3}–{gsm1:.3} (w {gsw0:.3}) / ×{gse0:.3}–{gse1:.3} / ×{gsb0:.3}–{gsb1:.3} |"
        );
    }

    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{joined}", joined = fails.join("\n"));
}
