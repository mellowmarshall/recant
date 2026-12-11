//! Issue #1826 (Refs #586) Part 1: Cached live `ngspice 45.2` runner, waveform
//! extractor, and portable store serializer for the `10` ASAP7 BSIM-CMG
//! antipodal T/H front-end transient decks ([`crate::bank_corner_th`]).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_corner_hot::design_at;
use crate::bank_corner_relock::{CornerTau, design_for_tau};
use crate::bank_corner_th::{
    FrontEndMetrics, FrontEndPerturb, TH_CAPS_FF, TH_EDGE_S, TH_QINJ_SETTLE_S, ThCausalControls,
    ThDeckResult, ThDeckSpec, ktc_noise_v, th_deck_body, th_deck_specs, th_store_key,
};
use crate::bank_slow::STROBES;
use crate::calibration::{self, Shift};
use crate::deck::Tools;
use crate::energy::{self, Table};
use crate::s2lal_cache::Cache;
use crate::s2lal_tran::{self, Run, col};
use crate::vdd_flavor as vf;

struct BranchMeas {
    track: f64,
    qinj: f64,
    droop_half: f64,
    droop_dc: f64,
    errs: [f64; 8],
}

fn eval_branch(
    tab: &Table,
    t: &[f64],
    vin: &[f64],
    tag: &str,
    t_samp: f64,
    p: f64,
) -> Result<BranchMeas, String> {
    let vh = col(tab, &format!("v(vh_{tag})"))?;
    let at = |x: f64| energy::interp(t, vh, x);
    let vin_s = energy::interp(t, vin, t_samp);
    let t_qi = t_samp + TH_EDGE_S + TH_QINJ_SETTLE_S;
    let (v_tr, v_qi) = (at(t_samp), at(t_qi));
    let (v_half, v_dc) = (at(t_samp + 0.5 * p), at(t_samp + 0.875 * p));
    let errs = std::array::from_fn(|k| {
        let tk = if k == 0 {
            t_qi
        } else {
            t_samp + k as f64 * 0.125 * p
        };
        at(tk) - vin_s
    });
    Ok(BranchMeas {
        track: v_tr - vin_s,
        qinj: v_qi - v_tr,
        droop_half: v_half - v_qi,
        droop_dc: v_dc - v_qi,
        errs,
    })
}

struct BranchEnergy {
    e_gate: f64,
    e_sw: f64,
    e_diss: f64,
    kcl_err: f64,
    v_end: f64,
}

fn eval_branch_energy(
    tab: &Table,
    t: &[f64],
    vin: &[f64],
    tag: &str,
    (cap_f, vdd): (f64, f64),
    (t_on, t_samp, p): (f64, f64, f64),
) -> Result<BranchEnergy, String> {
    let (t0, t1) = (t_on - 2.0 * TH_EDGE_S, t_samp + 0.875 * p);
    let vh = col(tab, &format!("v(vh_{tag})"))?;
    let e_gate = energy::integrate(
        t,
        col(tab, &format!("v(phi_{tag})"))?,
        col(tab, &format!("i(vphi_{tag})"))?,
        -1.0,
        t0,
        t1,
    )
    .net()
        + energy::integrate(
            t,
            col(tab, &format!("v(phib_{tag})"))?,
            col(tab, &format!("i(vphib_{tag})"))?,
            -1.0,
            t0,
            t1,
        )
        .net();
    let e_rail = energy::integrate(t, vin, col(tab, &format!("i(vms_{tag})"))?, 1.0, t0, t1).net();
    let v_vdd = vec![vdd; t.len()];
    let e_body =
        energy::integrate(t, &v_vdd, col(tab, &format!("i(vbp_{tag})"))?, 1.0, t0, t1).net();
    let (v0, v1) = (energy::interp(t, vh, t0), energy::interp(t, vh, t1));
    let du_cap = 0.5 * cap_f * (v1 * v1 - v0 * v0);
    let ones = vec![1.0; t.len()];
    let q_cap = energy::integrate(t, &ones, col(tab, &format!("i(vmc_{tag})"))?, 1.0, t0, t1).net();
    Ok(BranchEnergy {
        e_gate,
        e_sw: e_rail + e_body - du_cap,
        e_diss: e_gate + e_rail + e_body - du_cap,
        kcl_err: (q_cap - cap_f * (v1 - v0)).abs() / (cap_f * vdd),
        v_end: v1,
    })
}

fn max_abs(xs: [f64; 4]) -> f64 {
    xs.into_iter().map(f64::abs).fold(0.0f64, f64::max)
}

fn extract_deck_result(spec: &ThDeckSpec, tab: &Table) -> Result<ThDeckResult, String> {
    let (time, vin_ev, vin_cl) = (
        col(tab, "time")?,
        col(tab, "v(vin_ev)")?,
        col(tab, "v(vin_cl)")?,
    );
    let p = 1.0 / spec.hz;
    let phs = [
        ("mf", 0.125 * p, 0.25 * p),
        ("lo", 0.375 * p, 0.5 * p),
        ("mr", 0.625 * p, 0.75 * p),
        ("hi", 0.875 * p, p),
    ];
    let (mut caps, mut ctrls) = (Vec::with_capacity(4), Vec::with_capacity(4));
    for (ci, &cap_ff) in TH_CAPS_FF.iter().enumerate() {
        let cap_f = cap_ff * 1e-15;
        let mut ev = Vec::with_capacity(4);
        let mut cl = Vec::with_capacity(4);
        let mut en = Vec::with_capacity(4);
        for &(nm, t_on, t_s) in &phs {
            let (te, tc) = (format!("{nm}_ev_c{ci}"), format!("{nm}_cl_c{ci}"));
            ev.push(eval_branch(tab, time, vin_ev, &te, t_s, p)?);
            cl.push(eval_branch(tab, time, vin_cl, &tc, t_s, p)?);
            en.push(eval_branch_energy(
                tab,
                time,
                vin_ev,
                &te,
                (cap_f, spec.vdd),
                (t_on, t_s, p),
            )?);
        }
        let (mf, lo, mr, hi) = (&ev[0], &ev[1], &ev[2], &ev[3]);
        let (mfc, loc, mrc, hic) = (&cl[0], &cl[1], &cl[2], &cl[3]);
        let odd_hi = 0.5 * (hi.errs[0] - lo.errs[4]);
        let odd_lo = 0.5 * (lo.errs[0] - hi.errs[4]);
        let odd_fall = 0.5 * (mf.errs[0] - mr.errs[4]);
        let odd_rise = 0.5 * (mr.errs[0] - mf.errs[4]);
        let ev2o = max_abs([
            odd_hi - 0.5 * (hic.errs[0] - loc.errs[4]),
            odd_lo - 0.5 * (loc.errs[0] - hic.errs[4]),
            odd_fall - 0.5 * (mfc.errs[0] - mrc.errs[4]),
            odd_rise - 0.5 * (mrc.errs[0] - mfc.errs[4]),
        ]);
        let dc_bias = (hi.errs[7]
            + hi.errs[6]
            + mf.errs[5]
            + lo.errs[4]
            + lo.errs[3]
            + lo.errs[2]
            + mr.errs[1]
            + hi.errs[0])
            / 8.0;
        let (emf, elo, emr, ehi) = (&en[0], &en[1], &en[2], &en[3]);
        let v_ends = [
            ehi.v_end, ehi.v_end, emf.v_end, elo.v_end, elo.v_end, elo.v_end, emr.v_end, ehi.v_end,
        ];
        let v_avg = v_ends.iter().sum::<f64>() / STROBES as f64;
        let e_share: f64 = v_ends
            .iter()
            .map(|&v| 0.5 * cap_f * (v - v_avg).powi(2))
            .sum();
        let e_gate = 3.0 * ehi.e_gate + 3.0 * elo.e_gate + emf.e_gate + emr.e_gate;
        let e_samp = 3.0 * ehi.e_sw + 3.0 * elo.e_sw + emf.e_sw + emr.e_sw + e_share;
        let kcl = [ehi.kcl_err, elo.kcl_err, emf.kcl_err, emr.kcl_err]
            .into_iter()
            .fold(0.0f64, f64::max);
        let min_diss = [ehi.e_diss, elo.e_diss, emf.e_diss, emr.e_diss]
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        let (sig1, sig_odd, sig_dc) = ktc_noise_v(spec.cond.temp, cap_f);
        caps.push(FrontEndMetrics {
            cap_ff,
            track_flat_mv: hi.track.abs().max(lo.track.abs()) * 1e3,
            track_mid_mv: mf.track.abs().max(mr.track.abs()) * 1e3,
            qinj_max_mv: max_abs([hi.qinj, lo.qinj, mf.qinj, mr.qinj]) * 1e3,
            qinj_hi_mv: hi.qinj * 1e3,
            droop_half_mv: max_abs([hi.droop_half, lo.droop_half, mf.droop_half, mr.droop_half])
                * 1e3,
            droop_dc_mv: max_abs([hi.droop_dc, lo.droop_dc, mf.droop_dc, mr.droop_dc]) * 1e3,
            even_to_odd_mv: ev2o * 1e3,
            dc_bias_mv: dc_bias * 1e3,
            sigma_ktc_mv: sig1 * 1e3,
            sigma_ktc_diff_mv: sig_odd * 1e3,
            e_gate_fj: e_gate * 1e15,
            e_sample_fj: e_samp * 1e15,
            kcl_rel_err: kcl,
            min_branch_diss_fj: min_diss * 1e15,
            perturb: FrontEndPerturb {
                odd_hi_v: odd_hi,
                odd_lo_v: odd_lo,
                odd_fall_v: odd_fall,
                odd_rise_v: odd_rise,
                dc_bias_v: dc_bias,
                sigma_ktc_odd_v: sig_odd,
                sigma_ktc_dc_v: sig_dc,
            },
        });
        if spec.has_controls {
            let dlo = eval_branch(tab, time, vin_ev, &format!("lo_dm_c{ci}"), 0.5 * p, p)?;
            let dhi = eval_branch(tab, time, vin_ev, &format!("hi_dm_c{ci}"), p, p)?;
            let slo = eval_branch(tab, time, vin_ev, &format!("lo_sl_c{ci}"), 0.5 * p, p)?;
            let shi = eval_branch(tab, time, vin_ev, &format!("hi_sl_c{ci}"), p, p)?;
            ctrls.push(ThCausalControls {
                cap_ff,
                dummy_qinj_hi_mv: dhi.qinj.abs() * 1e3,
                dummy_qinj_max_mv: dhi.qinj.abs().max(dlo.qinj.abs()) * 1e3,
                dummy_droop_half_mv: dhi.droop_half.abs().max(dlo.droop_half.abs()) * 1e3,
                slvt_droop_half_mv: shi.droop_half.abs().max(slo.droop_half.abs()) * 1e3,
                slvt_droop_dc_mv: shi.droop_dc.abs().max(slo.droop_dc.abs()) * 1e3,
            });
        }
    }
    Ok(ThDeckResult {
        spec: *spec,
        caps: caps.try_into().unwrap(),
        controls: spec.has_controls.then(|| ctrls.try_into().unwrap()),
    })
}

fn serialize_result(r: &ThDeckResult) -> String {
    let mut s = String::new();
    for m in &r.caps {
        let p = m.perturb;
        let vals = [
            m.cap_ff,
            m.track_flat_mv,
            m.track_mid_mv,
            m.qinj_max_mv,
            m.qinj_hi_mv,
            m.droop_half_mv,
            m.droop_dc_mv,
            m.even_to_odd_mv,
            m.dc_bias_mv,
            m.sigma_ktc_mv,
            m.sigma_ktc_diff_mv,
            m.e_gate_fj,
            m.e_sample_fj,
            m.kcl_rel_err,
            m.min_branch_diss_fj,
            p.odd_hi_v,
            p.odd_lo_v,
            p.odd_fall_v,
            p.odd_rise_v,
            p.dc_bias_v,
            p.sigma_ktc_odd_v,
            p.sigma_ktc_dc_v,
        ];
        let row: Vec<String> = vals.iter().map(|x| format!("{x:e}")).collect();
        let _ = writeln!(s, "m {}", row.join(" "));
    }
    if let Some(cs) = &r.controls {
        for c in cs {
            let vals = [
                c.cap_ff,
                c.dummy_qinj_hi_mv,
                c.dummy_qinj_max_mv,
                c.dummy_droop_half_mv,
                c.slvt_droop_half_mv,
                c.slvt_droop_dc_mv,
            ];
            let row: Vec<String> = vals.iter().map(|x| format!("{x:e}")).collect();
            let _ = writeln!(s, "c {}", row.join(" "));
        }
    }
    s
}

fn parse_result(spec: &ThDeckSpec, text: &str) -> Option<ThDeckResult> {
    let (mut caps, mut ctrls) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ')?;
        let x: Vec<f64> = rest
            .split_whitespace()
            .map(|w| w.parse().ok())
            .collect::<Option<_>>()?;
        if !x.iter().all(|v| v.is_finite()) {
            return None;
        }
        match tag {
            "m" if x.len() == 22 => caps.push(FrontEndMetrics {
                cap_ff: x[0],
                track_flat_mv: x[1],
                track_mid_mv: x[2],
                qinj_max_mv: x[3],
                qinj_hi_mv: x[4],
                droop_half_mv: x[5],
                droop_dc_mv: x[6],
                even_to_odd_mv: x[7],
                dc_bias_mv: x[8],
                sigma_ktc_mv: x[9],
                sigma_ktc_diff_mv: x[10],
                e_gate_fj: x[11],
                e_sample_fj: x[12],
                kcl_rel_err: x[13],
                min_branch_diss_fj: x[14],
                perturb: FrontEndPerturb {
                    odd_hi_v: x[15],
                    odd_lo_v: x[16],
                    odd_fall_v: x[17],
                    odd_rise_v: x[18],
                    dc_bias_v: x[19],
                    sigma_ktc_odd_v: x[20],
                    sigma_ktc_dc_v: x[21],
                },
            }),
            "c" if x.len() == 6 => ctrls.push(ThCausalControls {
                cap_ff: x[0],
                dummy_qinj_hi_mv: x[1],
                dummy_qinj_max_mv: x[2],
                dummy_droop_half_mv: x[3],
                slvt_droop_half_mv: x[4],
                slvt_droop_dc_mv: x[5],
            }),
            _ => return None,
        }
    }
    let caps: [FrontEndMetrics; 4] = caps.try_into().ok()?;
    let controls = if spec.has_controls {
        Some(ctrls.try_into().ok()?)
    } else {
        None
    };
    Some(ThDeckResult {
        spec: *spec,
        caps,
        controls,
    })
}

struct TempLib(PathBuf);

impl Drop for TempLib {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn combined_sram_slvt_tools(
    sram_tl: &Tools,
    shift: (f64, f64),
    idx: usize,
) -> Result<(Tools, TempLib), String> {
    let text = std::fs::read_to_string(&sram_tl.models).map_err(|e| e.to_string())?;
    let (nm, pm) = Flavor::Slvt.models();
    let shifts = [
        Shift {
            model: &nm,
            dvtshift: shift.0,
        },
        Shift {
            model: &pm,
            dvtshift: shift.1,
        },
    ];
    let merged = calibration::apply(&text, &shifts).ok_or("SLVT models missing from FF card")?;
    let p = std::env::temp_dir().join(format!("th-ff-sram-slvt-{}-{idx}.lib", std::process::id()));
    std::fs::write(&p, merged).map_err(|e| e.to_string())?;
    Ok((
        Tools {
            models: p.clone(),
            ..sram_tl.clone()
        },
        TempLib(p),
    ))
}

/// Run or replay all `10` Part 1 BSIM-CMG T/H transient decks cached under `root/corner-th/`.
pub fn run_th_frontend_decks(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    workers: usize,
) -> Result<[ThDeckResult; 10], String> {
    let (cosim, th_dir) = (root.join("bank-cosim"), root.join("corner-th"));
    for d in [&cosim, &th_dir] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools_dir = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let specs = th_deck_specs();
    let mut benches = Vec::with_capacity(specs.len());
    for sp in &specs {
        benches.push(vf::bench(&tools_dir, &mut cache, Flavor::Sram, sp.cond)?);
    }
    let slvt_ff125 = vf::bench(&tools_dir, &mut cache, Flavor::Slvt, specs[5].cond)?;
    let (t0, next) = (Instant::now(), AtomicUsize::new(0));
    type DeckOut = Result<(ThDeckResult, f64), String>;
    let out: Mutex<Vec<Option<DeckOut>>> = Mutex::new((0..specs.len()).map(|_| None).collect());

    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(sp) = specs.get(i) else { break };
                    let (tr0, b) = (Instant::now(), &benches[i]);
                    let nom_vdd = if sp.pick == 0 { 0.70 } else { 0.60 };
                    let d = if (sp.vdd - nom_vdd).abs() < 1e-9 {
                        design_for_tau(sp.pick, taus[sp.pick][0].tau_s)
                    } else {
                        design_at(sp.label, sp.hz, sp.vdd, taus[sp.pick][0].tau_s)
                    };
                    let res = (|| -> Result<(ThDeckResult, f64), String> {
                        let merged = if sp.has_controls {
                            Some(combined_sram_slvt_tools(b.tools(), slvt_ff125.tg.shift, i)?)
                        } else {
                            None
                        };
                        let tl = merged.as_ref().map_or_else(|| b.tools(), |(t, _)| t);
                        let slvt_p = sp.has_controls.then_some(&slvt_ff125.setup.pair);
                        let (body, vecs) = th_deck_body(sp, &b.setup.pair, slvt_p, &d);
                        let cp = th_dir.join(format!("{}.txt", th_store_key(tl, sp, &body)?));
                        let got = if let Some(hit) = std::fs::read_to_string(&cp)
                            .ok()
                            .and_then(|s| parse_result(sp, &s))
                        {
                            hit
                        } else {
                            let p = 1.0 / sp.hz;
                            let run = Run {
                                title: sp.label,
                                temp: sp.cond.temp,
                                vdd: sp.vdd,
                                tstop: 2.0 * p,
                                tmax: p / 400.0,
                                saved: Some(&[]),
                            };
                            let (tab, _) =
                                s2lal_tran::steered_threads(tl, &run, 1, &body, ("", ""), &vecs)?;
                            let parsed = extract_deck_result(sp, &tab)?;
                            std::fs::write(&cp, serialize_result(&parsed))
                                .map_err(|e| e.to_string())?;
                            parsed
                        };
                        drop(merged);
                        Ok((got, tr0.elapsed().as_secs_f64()))
                    })();
                    out.lock().unwrap()[i] = Some(res);
                }
            }));
        }
    });
    let tot = t0.elapsed().as_secs_f64();
    let pairs: Vec<(ThDeckResult, f64)> = out
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect::<Result<_, _>>()?;
    let mut vec = Vec::with_capacity(10);
    for (i, (got, dt)) in pairs.into_iter().enumerate() {
        log_deck_result(i, dt, tot, &got);
        vec.push(got);
    }
    Ok(vec.try_into().unwrap())
}

fn log_deck_result(i: usize, dt: f64, tot: f64, r: &ThDeckResult) {
    let lbl = r.spec.label;
    for m in &r.caps {
        let (f, md, q) = (m.track_flat_mv, m.track_mid_mv, m.qinj_max_mv);
        let (dh, dd, e2o) = (m.droop_half_mv, m.droop_dc_mv, m.even_to_odd_mv);
        let (dc, ktc, eg, es) = (
            m.dc_bias_mv,
            m.sigma_ktc_diff_mv,
            m.e_gate_fj,
            m.e_sample_fj,
        );
        let (kcl, ds) = (m.kcl_rel_err, m.min_branch_diss_fj);
        eprintln!(
            "  P1-TH [{:02}/10 {dt:.1}s {tot:.1}s] {lbl:<15} C={:>3.0}fF | trk={f:.3}/{md:.3}mV qi={q:.3}mV drp={dh:.3}/{dd:.3}mV ev2o={e2o:.4}mV dc={dc:+.3}mV ktc={ktc:.3}mV | Eg={eg:.3}fJ Es={es:.3}fJ kcl={kcl:.2e} diss={ds:.3}fJ",
            i + 1,
            m.cap_ff
        );
    }
    if let Some(cs) = &r.controls {
        for c in cs {
            let (qh, qm, dd) = (
                c.dummy_qinj_hi_mv,
                c.dummy_qinj_max_mv,
                c.dummy_droop_half_mv,
            );
            let (sh, sd) = (c.slvt_droop_half_mv, c.slvt_droop_dc_mv);
            eprintln!(
                "  P1-TH-CTRL {lbl:<15} C={:>3.0}fF | dum_qi={qh:.3}/{qm:.3}mV dum_drp={dd:.3}mV | SLVT_drp={sh:.3}/{sd:.3}mV",
                c.cap_ff
            );
        }
    }
}
