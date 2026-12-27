//! Deterministic, self-contained `ngspice 45.2` transient deck emitter for
//! resonant adiabatic schedule signoff.

use std::f64::consts::PI;
use std::fmt::Write as _;

use super::SignoffError;
use super::deck_validate::{DeckSummary, validate_deck};
use super::model::{
    HTreeSpec, HybridBondBridgeSpec, ResonantTankSpec, ScheduleCandidate, SignoffBenchmark,
};

/// Structurally validated `ngspice 45.2` transient deck for one schedule candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmittedDeck {
    /// Candidate name this deck represents.
    pub candidate_name: String,
    /// Complete deterministic SPICE netlist text.
    pub deck: String,
    /// Verified structural element and directive counts.
    pub summary: DeckSummary,
    /// Number of cycles covered by the steady-state `.meas` window.
    pub window_cycles: usize,
    /// Primary island phase count (`4` or `8`).
    pub primary_phases: usize,
    /// Secondary island phase count (`0`, `4`, or `8`).
    pub secondary_phases: usize,
    /// Number of cross-island vertical hybrid-bond bridge links.
    pub hybrid_bridge_links: usize,
}

struct IslandEmitCtx<'a> {
    prefix: &'a str,
    subckt_name: &'a str,
    sus_model: &'a str,
    eval_model: &'a str,
    tank: &'a ResonantTankSpec,
    htree: &'a HTreeSpec,
    loads: &'a [f64],
}

struct MeasWindow {
    v_mid: f64,
    period: f64,
    sim_cycles: usize,
    t1: f64,
    t2: f64,
}

fn fmt_sci(v: f64) -> String {
    let clean = if v == 0.0 { 0.0 } else { v };
    format!("{clean:.9e}")
}

fn sanitize_comment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn emit_htree_subckt(out: &mut String, name: &str, htree: &HTreeSpec, v_mid: f64) {
    let r_seg = htree.r_tree_ohm / htree.stages as f64;
    let c_seg = htree.c_wire_f / htree.stages as f64;
    let _ = writeln!(out, ".subckt {name} root leaf gnd vinit={}", fmt_sci(v_mid));
    for k in 0..htree.stages {
        let a = if k == 0 {
            "root".to_string()
        } else {
            format!("n{k}")
        };
        let b = if k + 1 == htree.stages {
            "leaf".to_string()
        } else {
            format!("n{}", k + 1)
        };
        let _ = writeln!(out, "Rht_{k} {a} {b} {}", fmt_sci(r_seg));
        let c_val = if k == 0 { 0.5 * c_seg } else { c_seg };
        let _ = writeln!(out, "Cht_{k} {a} gnd {} IC={{vinit}}", fmt_sci(c_val));
    }
    let _ = writeln!(
        out,
        "Cht_{} leaf gnd {} IC={{vinit}}",
        htree.stages,
        fmt_sci(0.5 * c_seg)
    );
    let _ = writeln!(out, ".ends {name}\n");
}

fn emit_hybrid_bridge_subckt(out: &mut String, hb: &HybridBondBridgeSpec, v_mid: f64) {
    let r_half = 0.5 * hb.r_bridge_ohm;
    let c_end = 0.25 * hb.c_bridge_f;
    let c_mid = 0.5 * hb.c_bridge_f;
    let _ = writeln!(
        out,
        ".subckt hybrid_bridge pa pb gnd vinit={}",
        fmt_sci(v_mid)
    );
    let _ = writeln!(out, "Rhb_0 pa mid {}", fmt_sci(r_half));
    let _ = writeln!(out, "Rhb_1 mid pb {}", fmt_sci(r_half));
    let _ = writeln!(out, "Chb_0 pa gnd {} IC={{vinit}}", fmt_sci(c_end));
    let _ = writeln!(out, "Chb_1 mid gnd {} IC={{vinit}}", fmt_sci(c_mid));
    let _ = writeln!(out, "Chb_2 pb gnd {} IC={{vinit}}", fmt_sci(c_end));
    let _ = writeln!(out, ".ends hybrid_bridge\n");
}

fn emit_island_phases(
    out: &mut String,
    ic_pairs: &mut Vec<(String, f64)>,
    ctx: &IslandEmitCtx<'_>,
) {
    let n = ctx.loads.len();
    let period = 1.0 / ctx.tank.freq_hz;
    let omega = 2.0 * PI * ctx.tank.freq_hz;
    let v_mid = 0.5 * ctx.tank.vdd_v;
    let amp = 0.5 * ctx.tank.vdd_v;
    let c_mean = ctx.loads.iter().sum::<f64>() / n as f64;
    let c_nom = ctx.tank.c_ballast_f + ctx.htree.c_wire_f + c_mean;
    let tr = 0.015 * period;
    let pw = 0.10 * period;
    let half_w = tr + 0.5 * pw;
    let pfx = ctx.prefix;

    for (p, &cp) in ctx.loads.iter().enumerate() {
        let phi = 2.0 * PI * p as f64 / n as f64;
        let v0 = v_mid - amp * phi.sin();
        let i0 = c_nom * amp * omega * phi.cos();
        let t_crest = ((p as f64 / n as f64 + 0.25).rem_euclid(1.0)) * period;
        let t_trough = ((p as f64 / n as f64 + 0.75).rem_euclid(1.0)) * period;
        let td_hi = (t_crest - half_w).rem_euclid(period);
        let td_lo = (t_trough - half_w).rem_euclid(period);

        let tank_node = format!("tank{pfx}{p}");
        let leaf_node = format!("leaf{pfx}{p}");
        ic_pairs.push((tank_node.clone(), v0));
        ic_pairs.push((leaf_node.clone(), v0));

        let _ = writeln!(
            out,
            "L{pfx}{p} vmid tl{pfx}{p} {} IC={}",
            fmt_sci(ctx.tank.l_tank_h),
            fmt_sci(i0)
        );
        let _ = writeln!(
            out,
            "Rcoil{pfx}{p} tl{pfx}{p} {tank_node} {}",
            fmt_sci(ctx.tank.r_coil_ohm)
        );
        let _ = writeln!(
            out,
            "Cbal{pfx}{p} {tank_node} 0 {} IC={}",
            fmt_sci(ctx.tank.c_ballast_f),
            fmt_sci(v0)
        );
        let _ = writeln!(
            out,
            "Vdh{pfx}{p} dh{pfx}{p} 0 PULSE(0 1 {} {} {} {} {})",
            fmt_sci(td_hi),
            fmt_sci(tr),
            fmt_sci(tr),
            fmt_sci(pw),
            fmt_sci(period)
        );
        let _ = writeln!(
            out,
            "Vdl{pfx}{p} dl{pfx}{p} 0 PULSE(0 1 {} {} {} {} {})",
            fmt_sci(td_lo),
            fmt_sci(tr),
            fmt_sci(tr),
            fmt_sci(pw),
            fmt_sci(period)
        );
        let _ = writeln!(
            out,
            "Shi{pfx}{p} vsup {tank_node} dh{pfx}{p} 0 {}",
            ctx.sus_model
        );
        let _ = writeln!(
            out,
            "Slo{pfx}{p} {tank_node} 0 dl{pfx}{p} 0 {}",
            ctx.sus_model
        );
        let _ = writeln!(
            out,
            "Xht{pfx}{p} {tank_node} {leaf_node} 0 {} vinit={}",
            ctx.subckt_name,
            fmt_sci(v0)
        );

        if cp > 0.0 {
            let c_pin = 0.80 * cp;
            let c_sw = 0.20 * cp;
            let r_pin = ctx.tank.r_switch_ohm * (c_mean / cp);
            let _ = writeln!(
                out,
                "Rpin{pfx}{p} {leaf_node} lp{pfx}{p} {}",
                fmt_sci(r_pin)
            );
            let _ = writeln!(
                out,
                "Cpin{pfx}{p} lp{pfx}{p} 0 {} IC={}",
                fmt_sci(c_pin),
                fmt_sci(v0)
            );
            let _ = writeln!(
                out,
                "Sevh{pfx}{p} {leaf_node} lsh{pfx}{p} {leaf_node} 0 {}",
                ctx.eval_model
            );
            let _ = writeln!(
                out,
                "Cswh{pfx}{p} lsh{pfx}{p} 0 {} IC={}",
                fmt_sci(c_sw),
                fmt_sci(v0.max(v_mid))
            );
            let _ = writeln!(
                out,
                "Sevl{pfx}{p} {leaf_node} lsl{pfx}{p} vsup {leaf_node} {}",
                ctx.eval_model
            );
            let _ = writeln!(
                out,
                "Cswl{pfx}{p} lsl{pfx}{p} 0 {} IC={}",
                fmt_sci(c_sw),
                fmt_sci(v0.min(v_mid))
            );
        }
    }
    out.push('\n');
}

fn emit_island_measures(out: &mut String, prefix: &str, n_phases: usize, w: &MeasWindow) {
    let cross_cycle = w.sim_cycles - 2;
    for p in 0..n_phases {
        let _ = writeln!(
            out,
            ".meas tran il1_{prefix}{p} find i(L{prefix}{p}) at={}",
            fmt_sci(w.t1)
        );
        let _ = writeln!(
            out,
            ".meas tran il2_{prefix}{p} find i(L{prefix}{p}) at={}",
            fmt_sci(w.t2)
        );
        let _ = writeln!(
            out,
            ".meas tran vt1_{prefix}{p} find v(tank{prefix}{p}) at={}",
            fmt_sci(w.t1)
        );
        let _ = writeln!(
            out,
            ".meas tran vt2_{prefix}{p} find v(tank{prefix}{p}) at={}",
            fmt_sci(w.t2)
        );
        let t_nom = (cross_cycle as f64 + p as f64 / n_phases as f64) * w.period;
        let td_meas = t_nom - 0.25 * w.period;
        let _ = writeln!(
            out,
            ".meas tran tc_{prefix}{p} when v(leaf{prefix}{p})={} td={} rise=1",
            fmt_sci(w.v_mid),
            fmt_sci(td_meas)
        );
        let _ = writeln!(
            out,
            ".meas tran vpk_{prefix}{p} max v(leaf{prefix}{p}) from={} to={}",
            fmt_sci(w.t1),
            fmt_sci(w.t2)
        );
        let _ = writeln!(
            out,
            ".meas tran vmn_{prefix}{p} min v(leaf{prefix}{p}) from={} to={}",
            fmt_sci(w.t1),
            fmt_sci(w.t2)
        );
    }
}

/// Emit and structurally validate a self-contained `ngspice 45.2` transient deck.
pub fn emit_deck(
    bench: &SignoffBenchmark,
    candidate: &ScheduleCandidate,
) -> Result<EmittedDeck, SignoffError> {
    bench.validate()?;
    bench.validate_candidate(candidate)?;

    let period = 1.0 / bench.tank.freq_hz;
    let v_mid = 0.5 * bench.tank.vdd_v;
    let p_phases = bench.family.phase_count();
    let p_c_mean = candidate.c_phase_f.iter().sum::<f64>() / p_phases as f64;
    let p_c_nom = bench.tank.c_ballast_f + bench.htree.c_wire_f + p_c_mean;
    let r_sus_a = bench.tank.sustainer_ron(p_c_nom);

    let mut out = String::with_capacity(8192);
    let _ = writeln!(
        out,
        "* recant-spice schedule signoff deck | benchmark={} | candidate={} | edition={}",
        sanitize_comment(&bench.id),
        sanitize_comment(&candidate.name),
        sanitize_comment(&bench.edition)
    );
    let _ = writeln!(
        out,
        ".option reltol=1e-6 abstol=1e-15 vntol=1e-9 method=trap"
    );
    let _ = writeln!(
        out,
        ".model sw_sus_a sw(vt=0.5 vh=0.05 ron={} roff=1e9)",
        fmt_sci(r_sus_a)
    );
    let _ = writeln!(
        out,
        ".model sw_eval_a sw(vt={} vh={} ron={} roff=1e9)",
        fmt_sci(v_mid),
        fmt_sci(0.02 * bench.tank.vdd_v),
        fmt_sci(bench.tank.r_switch_ohm)
    );

    let mut s_phases = 0usize;
    let mut bridge_links = 0usize;
    if let Some(hb) = &bench.hybrid_bridge {
        s_phases = hb.secondary_family.phase_count();
        bridge_links = p_phases;
        let s_c_mean = candidate.secondary_c_phase_f.iter().sum::<f64>() / s_phases as f64;
        let s_c_nom = hb.secondary_tank.c_ballast_f + hb.secondary_htree.c_wire_f + s_c_mean;
        let r_sus_b = hb.secondary_tank.sustainer_ron(s_c_nom);
        let _ = writeln!(
            out,
            ".model sw_sus_b sw(vt=0.5 vh=0.05 ron={} roff=1e9)",
            fmt_sci(r_sus_b)
        );
        let _ = writeln!(
            out,
            ".model sw_eval_b sw(vt={} vh={} ron={} roff=1e9)",
            fmt_sci(v_mid),
            fmt_sci(0.02 * hb.secondary_tank.vdd_v),
            fmt_sci(hb.secondary_tank.r_switch_ohm)
        );
    }
    out.push('\n');

    emit_htree_subckt(&mut out, "htree_a", &bench.htree, v_mid);
    if let Some(hb) = &bench.hybrid_bridge {
        emit_htree_subckt(&mut out, "htree_b", &hb.secondary_htree, v_mid);
        emit_hybrid_bridge_subckt(&mut out, hb, v_mid);
    }

    let _ = writeln!(out, "Vsup vsup 0 DC {}", fmt_sci(bench.tank.vdd_v));
    let _ = writeln!(out, "Vmid vmid 0 DC {}\n", fmt_sci(v_mid));

    let mut ic_pairs = Vec::new();
    let primary_ctx = IslandEmitCtx {
        prefix: "a",
        subckt_name: "htree_a",
        sus_model: "sw_sus_a",
        eval_model: "sw_eval_a",
        tank: &bench.tank,
        htree: &bench.htree,
        loads: &candidate.c_phase_f,
    };
    emit_island_phases(&mut out, &mut ic_pairs, &primary_ctx);

    if let Some(hb) = &bench.hybrid_bridge {
        let secondary_ctx = IslandEmitCtx {
            prefix: "b",
            subckt_name: "htree_b",
            sus_model: "sw_sus_b",
            eval_model: "sw_eval_b",
            tank: &hb.secondary_tank,
            htree: &hb.secondary_htree,
            loads: &candidate.secondary_c_phase_f,
        };
        emit_island_phases(&mut out, &mut ic_pairs, &secondary_ctx);
        let ratio = s_phases / p_phases;
        let amp = 0.5 * bench.tank.vdd_v;
        for k in 0..p_phases {
            let b_idx = k * ratio;
            let phi = 2.0 * PI * k as f64 / p_phases as f64;
            let v0 = v_mid - amp * phi.sin();
            let _ = writeln!(
                out,
                "Xhb{k} leafa{k} leafb{b_idx} 0 hybrid_bridge vinit={}",
                fmt_sci(v0)
            );
        }
        out.push('\n');
    }

    out.push_str(".ic");
    for (node, val) in &ic_pairs {
        let _ = write!(out, " v({node})={}", fmt_sci(*val));
    }
    out.push('\n');

    let step = period / bench.steps_per_cycle as f64;
    let t_end = bench.sim_cycles as f64 * period;
    let t1 = (bench.sim_cycles - bench.steady_window_cycles) as f64 * period;
    let t2 = t_end;
    let _ = writeln!(
        out,
        ".tran {} {} 0 {} uic",
        fmt_sci(step),
        fmt_sci(t_end),
        fmt_sci(step)
    );
    let _ = writeln!(
        out,
        ".meas tran e_sup integ par('-i(vsup)*v(vsup)') from={} to={}",
        fmt_sci(t1),
        fmt_sci(t2)
    );
    let _ = writeln!(
        out,
        ".meas tran e_mid integ par('-i(vmid)*v(vmid)') from={} to={}",
        fmt_sci(t1),
        fmt_sci(t2)
    );
    let _ = writeln!(
        out,
        ".meas tran i_sup_avg avg par('-i(vsup)') from={} to={}",
        fmt_sci(t1),
        fmt_sci(t2)
    );
    let _ = writeln!(
        out,
        ".meas tran i_sup_peak max par('-i(vsup)') from={} to={}",
        fmt_sci(t1),
        fmt_sci(t2)
    );
    let _ = writeln!(
        out,
        ".meas tran i_sup_rms rms par('-i(vsup)') from={} to={}",
        fmt_sci(t1),
        fmt_sci(t2)
    );

    for c in 0..bench.steady_window_cycles {
        let tc0 = t1 + c as f64 * period;
        let tc1 = t1 + (c + 1) as f64 * period;
        let _ = writeln!(
            out,
            ".meas tran e_cyc_{c} integ par('-i(vsup)*v(vsup)-i(vmid)*v(vmid)') from={} to={}",
            fmt_sci(tc0),
            fmt_sci(tc1)
        );
    }

    let window = MeasWindow {
        v_mid,
        period,
        sim_cycles: bench.sim_cycles,
        t1,
        t2,
    };
    emit_island_measures(&mut out, "a", p_phases, &window);
    if let Some(hb) = &bench.hybrid_bridge {
        emit_island_measures(&mut out, "b", s_phases, &window);
        let ratio = s_phases / p_phases;
        let r_half = fmt_sci(0.5 * hb.r_bridge_ohm);
        for k in 0..p_phases {
            let b_idx = k * ratio;
            let va = format!("(v(leafa{k})-v(xhb{k}.mid))");
            let vb = format!("(v(xhb{k}.mid)-v(leafb{b_idx}))");
            let _ = writeln!(
                out,
                ".meas tran e_hb_{k} integ par('{va}*{va}/{r_half}+{vb}*{vb}/{r_half}') from={} to={}",
                fmt_sci(t1),
                fmt_sci(t2)
            );
        }
    }
    out.push_str(".end\n");

    let summary = validate_deck(&out)?;
    Ok(EmittedDeck {
        candidate_name: candidate.name.clone(),
        deck: out,
        summary,
        window_cycles: bench.steady_window_cycles,
        primary_phases: p_phases,
        secondary_phases: s_phases,
        hybrid_bridge_links: bridge_links,
    })
}
