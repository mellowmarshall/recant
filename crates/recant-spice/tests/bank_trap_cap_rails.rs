//! Full 8-rail (`φ0..φ7`) BSIM-CMG OSDI switched-`C_L` sweeps with direct
//! 8-phase `Shape::Evens` block `G` and pure-SPICE 8-rail `Δloss` (zero
//! `rail_y_cap` or `trap_cap_loss` `[model]` rails; issue #486).

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Cx, Design};
use recant_spice::bank_cosim::{Pattern, Split, mean_current};
use recant_spice::bank_cosim_jobs::{Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, CapTrim, DEFAULT_BANK, PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::{self as tcr, CapTrapped, TrapCapCycle};
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::bank_trap_run::{self as tr, Trapped};
use recant_spice::bank_trap_trim::Trim;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::vdd_flavor::Cond;
use std::sync::Mutex;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
const SEED_BASE: u64 = 0x478;
const WORKERS: usize = 18;
const RESIDUAL_PCT: f64 = 5.5;
const RESIDUAL_ABS_V: f64 = 6e-6;
const LOSS_FRAC: f64 = 0.03;
const LOSS_ABS_J: f64 = 5e-18;
type Got = Result<Vec<TrapCapCycle>, String>;

const B: f64 = BIAS_12_PCT;
const P: f64 = PREBIAS_PPM;

/// `(label, drift_ppm, err, bias, prebias_ppm, non_phi2_seeds)`
const CASES8: [(&str, f64, f64, f64, f64, u64); 6] = [
    ("0 ppm, bypass", 0.0, 0.0, 0.0, 0.0, 3),
    ("-286 ppm, err +25%, bias +12%", -286.0, 0.25, B, 0.0, 3),
    ("-286 ppm, err -25%, bias +12%", -286.0, -0.25, B, 0.0, 3),
    ("0 ppm, prebias 500 ppm", 0.0, 0.0, 0.0, P, 1),
    (
        "+286 ppm, prebias 500 ppm, err -25%",
        286.0,
        -0.25,
        0.0,
        P,
        1,
    ),
    (
        "+286 ppm, prebias 500 ppm, err +25%, bias +12%",
        286.0,
        0.25,
        B,
        P,
        1,
    ),
];

fn mv(v: &[Cx; 3]) -> String {
    v.iter()
        .map(|x| format!("{:.3}", x.abs() * 1e3))
        .collect::<Vec<_>>()
        .join("/")
}

fn model_v(plant: &Design, s: &Split, tau: f64, act: CapAct<'_>, mi: &[Cx]) -> [Cx; 3] {
    EVENS.map(|k| be::voltage(tc::rail_y_cap(plant, s, tau, act, k), s.replicas, mi[k]))
}

fn pwl_scaled(v: [Cx; 3]) -> [Cx; 3] {
    [0, 1, 2].map(|q| v[q].scale(tr::pwl_gain(EVENS[q])))
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn full_eight_rail_switched_cap_sweeps_and_direct_block_g() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let d = &trapped.design;
    let (bt, nmos, temp, timing, vdd, tau) = (
        trapped.bench.tools(),
        &trapped.bench.setup.pair.nmos,
        trapped.bench.setup.temp,
        &trapped.timing,
        d.pick.vdd,
        plain.stage.tau,
    );
    let sw =
        tc::measure_switch(bt, nmos, CONTACT_OHM_FIN, vdd, temp, Some(STORE.as_ref())).unwrap();
    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let base_block = block_of(&blocks, Pattern::Random);
    let ((del0, kept0), del_by_rail) =
        (rl::block_energy(base_block), rl::rail_delivered(base_block));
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

    let mut ideal_base_sp = 0.0;
    for p in 0..TICKS {
        let mut s_loss = 0.0;
        for seed in 0..3u64 {
            let r = Trapped {
                tools: bt,
                temp,
                design: d,
                timing,
                ph: p,
                split: &reduced[p],
                source: &sources[p],
                trim: Some(Trim {
                    err: READING_ERROR,
                    rs: 0.0,
                }),
            };
            let cy = tr::run(
                &r,
                0.0,
                &tr::order(sources[p].len(), CYCLES, 0x426 + seed),
                STORE.as_ref(),
            )
            .unwrap();
            s_loss += rl::steady_trap_loss(&cy, STEADY);
        }
        ideal_base_sp += s_loss / 3.0;
    }
    let ideal_base_mod: f64 = rails_t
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

    let mut jobs: Vec<(usize, usize, u64)> = Vec::new();
    for (ci, &(.., n_other)) in CASES8.iter().enumerate() {
        for ph in 0..TICKS {
            let ns = if ph == 2 { 3 } else { n_other };
            for s in 0..ns {
                jobs.push((ci, ph, s));
            }
        }
    }
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Got>>> = Mutex::new(jobs.iter().map(|_| None).collect());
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
                    let Some(&(ci, ph, seed)) = jobs.get(idx) else {
                        break;
                    };
                    let (label, ppm, err, bias, pre, _) = CASES8[ci];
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
                        "    done [{}/{}]: φ{ph} {label} seed {seed}: {:?}",
                        idx + 1,
                        jobs.len(),
                        got.as_ref().map(Vec::len)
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
    let mut st: Vec<Vec<Vec<Steady>>> = vec![vec![Vec::new(); TICKS]; CASES8.len()];
    let mut losses: Vec<Vec<Vec<(f64, f64)>>> = vec![vec![Vec::new(); TICKS]; CASES8.len()];
    let (mut k2_pct_min, mut k2_pct_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut all_pct_min, mut all_pct_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut quiet_uv_max = 0.0_f64;

    for (&(ci, ph, seed), cy) in jobs.iter().zip(&done) {
        let (label, ppm, err, bias, pre, _) = CASES8[ci];
        let code = tc::pick_code(d, &DEFAULT_BANK, &sw, ppm, CapTrim::new(err, bias, pre));
        let (act, pl) = (
            CapAct::new(&DEFAULT_BANK, &sw, code),
            tc::drifted_plant(d, ppm, pre),
        );
        let s = rl::steady(
            &cy.iter()
                .map(TrapCapCycle::as_trap_cycle)
                .collect::<Vec<_>>(),
            STEADY,
        );
        let mv_raw = model_v(&pl, &rails_t[ph].split, tau, act, &mi[ph]);
        let gm = pwl_scaled(mv_raw);
        let dp = [0, 1, 2].map(|q| 100.0 * (s.mean[q].abs() / gm[q].abs() - 1.0));
        if gm[0].abs() >= 1e-4 {
            k2_pct_min = k2_pct_min.min(dp[0]);
            k2_pct_max = k2_pct_max.max(dp[0]);
        }
        for q in 0..3 {
            if gm[q].abs() >= 5e-5 {
                all_pct_min = all_pct_min.min(dp[q]);
                all_pct_max = all_pct_max.max(dp[q]);
            } else {
                quiet_uv_max = quiet_uv_max.max((s.mean[q].abs() - gm[q].abs()).abs() * 1e6);
            }
            if dp[q].abs() > RESIDUAL_PCT && (s.mean[q].abs() - gm[q].abs()).abs() > RESIDUAL_ABS_V
            {
                fails.push(format!(
                    "φ{ph} {label} s{seed} k_idx={q}: residual {:.2}%",
                    dp[q]
                ));
            }
        }
        let (mot_j, sw_j) = rl::steady_cap_loss(cy, STEADY);
        let (mod_mot, mod_sw) = tc::trap_cap_loss(d, &pl, act, mv_raw);
        let bad_mot =
            (mot_j / mod_mot - 1.0).abs() > LOSS_FRAC && (mot_j - mod_mot).abs() > LOSS_ABS_J;
        let bad_sw = (sw_j / mod_sw - 1.0).abs() > LOSS_FRAC && (sw_j - mod_sw).abs() > LOSS_ABS_J;
        if cy.len() != CYCLES || bad_mot || bad_sw {
            fails.push(format!(
                "φ{ph} {label} s{seed}: loss sp=({:.3},{:.3}) vs mod=({:.3},{:.3}) fJ",
                mot_j * 1e15,
                sw_j * 1e15,
                mod_mot * 1e15,
                mod_sw * 1e15
            ));
        }
        st[ci][ph].push(s);
        losses[ci][ph].push((mot_j, sw_j));
    }

    let mut sets: Vec<(usize, &'static str, Option<u64>, [Even; TICKS])> = Vec::new();
    for (ci, &(.., n_other)) in CASES8.iter().enumerate() {
        let es_m: [Even; TICKS] = std::array::from_fn(|p| {
            be::even_of(
                rl::largest(&st[ci][p].iter().map(|x| x.mean).collect::<Vec<_>>()),
                vdd,
            )
        });
        let es_w: [Even; TICKS] = std::array::from_fn(|p| {
            be::even_of(
                rl::largest(&st[ci][p].iter().map(|x| x.worst).collect::<Vec<_>>()),
                vdd,
            )
        });
        sets.push((ci, "mean", None, es_m));
        sets.push((ci, "worst-k2", None, es_w));
        if n_other == 3 {
            for s in 0..3u64 {
                let sd: [Even; TICKS] =
                    std::array::from_fn(|p| be::even_of(st[ci][p][s as usize].mean, vdd));
                sets.push((ci, "mean", Some(s), sd));
            }
        }
    }

    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        for &(_, _, seed_opt, es) in &sets {
            if seed_opt.is_none() || ramp == RAMPS[0] {
                for a in 0..TICKS {
                    bj.push((ramp, Some(Error::Even(es[a]))));
                    bj.push((ramp, Some(Error::Evens(rl::rot_evens(&es, a)))));
                }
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

    let ev_timings: Vec<_> = sets
        .iter()
        .map(|&(_, _, _, es)| plain.timing.with_shape(Shape::Evens(d.bank, es)))
        .collect();
    let ev_blocks = plain
        .blocks_at(COSIM.as_ref(), Pattern::Random, &ev_timings)
        .unwrap();
    let runs_p = ph::measure(&plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(&trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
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

    let (mut loss8_pct_min, mut loss8_pct_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut extra_sp_by_case = [0.0; CASES8.len()];
    eprintln!(
        "\n    8-rail model vs SPICE residuals ({} runs): k=2 (|V|>=0.1mV) [{k2_pct_min:+.2}%, {k2_pct_max:+.2}%], k=2/4/6 (>=50µV) [{all_pct_min:+.2}%, {all_pct_max:+.2}%], quiet <50µV max |ΔV|={quiet_uv_max:.2} µV; 0ppm base motional loss SPICE={:.3} vs model={:.3} fJ",
        jobs.len(),
        ideal_base_sp * 1e15,
        ideal_base_mod * 1e15,
    );
    for (ci, &(label, ppm, err, bias, pre, _)) in CASES8.iter().enumerate() {
        let code = tc::pick_code(d, &DEFAULT_BANK, &sw, ppm, CapTrim::new(err, bias, pre));
        let (act, pl) = (
            CapAct::new(&DEFAULT_BANK, &sw, code),
            tc::drifted_plant(d, ppm, pre),
        );
        let (mot8_sp, sw8_sp) = (0..TICKS).fold((0.0, 0.0), |acc, p| {
            let n = losses[ci][p].len() as f64;
            let m = losses[ci][p].iter().map(|x| x.0).sum::<f64>() / n;
            let s = losses[ci][p].iter().map(|x| x.1).sum::<f64>() / n;
            (acc.0 + m, acc.1 + s)
        });
        let (mot8_mod, sw8_mod) = rails_t.iter().fold((0.0, 0.0), |acc, r| {
            let (pm, ps) =
                tc::trap_cap_loss(d, &pl, act, model_v(&pl, &r.split, tau, act, &mi[r.ph]));
            (acc.0 + pm, acc.1 + ps)
        });
        let lp = 100.0 * ((mot8_sp + sw8_sp) / (mot8_mod + sw8_mod) - 1.0);
        let sp_pct = 100.0 * (sw8_sp / sw8_mod - 1.0);
        loss8_pct_min = loss8_pct_min.min(lp);
        loss8_pct_max = loss8_pct_max.max(lp);
        if lp.abs() > 100.0 * LOSS_FRAC || sp_pct.abs() > 100.0 * LOSS_FRAC {
            fails.push(format!(
                "{label}: 8-rail loss residual tot={lp:+.2}% sw={sp_pct:+.2}%"
            ));
        }
        extra_sp_by_case[ci] = (mot8_sp + sw8_sp) - ideal_base_sp;
        let k2_rails: Vec<String> = (0..TICKS)
            .map(|p| {
                let m = rl::largest(&st[ci][p].iter().map(|x| x.mean).collect::<Vec<_>>());
                format!("φ{p}:{}", mv(&m))
            })
            .collect();
        eprintln!(
            "    8-rail {label} ({code:?}): SPICE mot8={:.3} (mod {:.3}) sw8={:.3} (mod {:.3}) Δloss_sp={:+.2} (mod {:+.2}) fJ [tot {lp:+.2}%, sw {sp_pct:+.2}%] | mean mV {}",
            mot8_sp * 1e15,
            mot8_mod * 1e15,
            sw8_sp * 1e15,
            sw8_mod * 1e15,
            extra_sp_by_case[ci] * 1e15,
            ((mot8_mod + sw8_mod) - ideal_base_mod) * 1e15,
            k2_rails.join(" "),
        );
    }
    eprintln!(
        "    8-rail total (mot+sw) SPICE vs model span: [{loss8_pct_min:+.2}%, {loss8_pct_max:+.2}%]"
    );

    eprintln!(
        "\n| case | kind | scope | max cell Evens (10/1 MHz ×2°) | block Δkept/D (pt) | 8-rail SPICE Δloss (fJ) | G Each (costliest-φ [I] / cell-Evens [I] / pure-SPICE block-Evens) | G Shared (costliest-φ [I] / cell-Evens [I] / pure-SPICE block-Evens) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    for (idx, &(ci, kind, seed_opt, es)) in sets.iter().enumerate() {
        let cname = CASES8[ci].0;
        let scope = seed_opt.map_or_else(|| "envelope".into(), |s| format!("seed {s}"));
        let r_single: [f64; TICKS] =
            std::array::from_fn(|a| bm::rise(&pts, RAMPS[0], Error::Even(es[a])).unwrap());
        let r_ev10: [f64; TICKS] = std::array::from_fn(|a| {
            bm::rise(&pts, RAMPS[0], Error::Evens(rl::rot_evens(&es, a))).unwrap()
        });
        let m10 = r_ev10.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let ramp_str = if seed_opt.is_none() {
            let r_ev1: [f64; TICKS] = std::array::from_fn(|a| {
                bm::rise(&pts, RAMPS[1], Error::Evens(rl::rot_evens(&es, a))).unwrap()
            });
            for a in 0..TICKS {
                let r_s1 = bm::rise(&pts, RAMPS[1], Error::Even(es[a])).unwrap();
                let sat_1m = ci == 5 && a == 2;
                if !rl::within(r_single[a], two[0])
                    || !rl::within(r_s1, two[1])
                    || !rl::within(r_ev10[a], two[0])
                    || (!sat_1m && !rl::within(r_ev1[a], two[1]))
                    || (sat_1m && (rl::within(r_ev1[a], two[1]) || r_ev1[a] > 0.36 * two[1]))
                {
                    fails.push(format!("{cname} {kind} phase {a}: unexpected even budget"));
                }
            }
            let m1 = r_ev1.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            format!("{:+.2}×/{:+.2}×", m10 / two[0], m1 / two[1])
        } else {
            format!("{:+.2}×/—", m10 / two[0])
        };
        if !ev_blocks[idx].outcome.functional() {
            fails.push(format!("{cname} {kind} {scope}: 8-phase block failed"));
        }
        let (_, wr) = rl::costliest(&r_single);
        let (_, ev_cl) = rl::delivered_share(&r_ev10, &del_by_rail);
        let (del_b, kept_b) = rl::block_energy(&ev_blocks[idx]);
        let blk_pt = 100.0 * (kept_b - kept0) / del0;
        let extra = extra_sp_by_case[ci];
        let g_span = |base: [f64; 2], et: [f64; 2], k_e: f64, d_e: f64| -> [f64; 2] {
            let l = cost::loss_per_op(k_e, d_e, et.map(|e| e - extra / ct_v2));
            [base[0] / l[0], base[1] / l[1]]
                .into_iter()
                .fold([f64::INFINITY, f64::NEG_INFINITY], |acc, v| {
                    [acc[0].min(v), acc[1].max(v)]
                })
        };
        let (ge_w, ge_c, ge_b) = (
            g_span(base_e, et_e, kept0 + wr.max(0.0) * del0, del0),
            g_span(base_e, et_e, kept0 + ev_cl * del0, del0),
            g_span(base_e, et_e, kept_b, del_b),
        );
        let (gs_w, gs_c, gs_b) = (
            g_span(base_s, et_s, kept0 + wr.max(0.0) * del0, del0),
            g_span(base_s, et_s, kept0 + ev_cl * del0, del0),
            g_span(base_s, et_s, kept_b, del_b),
        );
        if ge_b[0] < ge_w[0] - 1e-3 || gs_b[0] < gs_w[0] - 1e-3 {
            fails.push(format!(
                "{cname} {kind} {scope}: block G below single-rail bound"
            ));
        }
        eprintln!(
            "| {cname} | {kind} | {scope} | {ramp_str} | {blk_pt:+.3} | {:+.2} | ×{:.3}–{:.3} / ×{:.3}–{:.3} / ×{:.3}–{:.3} | ×{:.3}–{:.3} / ×{:.3}–{:.3} / ×{:.3}–{:.3} |",
            extra * 1e15,
            ge_w[0],
            ge_w[1],
            ge_c[0],
            ge_c[1],
            ge_b[0],
            ge_b[1],
            gs_w[0],
            gs_w[1],
            gs_c[0],
            gs_c[1],
            gs_b[0],
            gs_b[1],
        );
    }

    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
