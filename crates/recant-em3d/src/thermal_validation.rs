use crate::{Result, Stack, solve_stack, thermal_fem::silicon};
use serde_json::{Value, json};
fn error(a: f64, b: f64) -> f64 {
    100. * (a / b - 1.).abs()
}

#[doc = "Run the uniform stack, hotspot refinement, runaway and bond sensitivity cases."]
pub fn thermal_validation() -> Result<Value> {
    let uniform = Stack {
        tiers: 8,
        tsv_area_frac: 0.05,
        q_tank_ref: 80.,
        p_leak_ref_per_tier_w: 0.,
        hotspot_ratio: 1.,
        h_sink_w_m2k: 10000.,
        ..Stack::default()
    };
    let u = solve_stack(&uniform, 4)?;
    let sink = 1. + 150e-6 / (385. * 1e-4);
    let si = 30e-6 / (silicon(25. + 0.5 * u.max_dt_k) * 1e-4);
    let bd = u.r_bond_k_mm2_per_w * 1e-2;
    let mut top = 0.;
    let mut worst: f64 = 0.;
    for (i, &m) in u.tier_mean_dt_k.iter().enumerate() {
        top +=
            u.total_power_w * (8 - i) as f64 / 8. * if i == 0 { sink + 0.5 * si } else { bd + si };
        worst = worst.max(error(m, top));
    }
    let probe = Stack {
        tiers: 12,
        hotspot_ratio: 2.8,
        tsv_area_frac: 0.02,
        p_circ_per_tier_w: 35.,
        p_active_per_tier_w: 3.,
        p_leak_ref_per_tier_w: 0.25,
        h_sink_w_m2k: 6000.,
        ..Stack::default()
    };
    if !matches!(solve_stack(&probe, 6), Err("thermal runaway")) {
        return Err("runaway probe failed");
    }
    let nominal = Stack {
        tsv_area_frac: 0.05,
        p_circ_per_tier_w: 24.,
        h_sink_w_m2k: 15000.,
        ..Stack::default()
    };
    let a = solve_stack(&nominal, 6)?;
    let b = solve_stack(&nominal, 10)?;
    let dt = error(a.max_dt_k, b.max_dt_k);
    let det = error(a.tier_detune_spread_ppm, b.tier_detune_spread_ppm);
    let mut cases = json!({});
    for (name, tsv_area_frac, tbr_m2k_w, beol_bond_thick_um) in [
        ("microbump_underfill_1pct", 0.01, 5e-8, 20.),
        ("hybrid_bond_2pct", 0.02, 2.5e-8, 12.),
        ("dense_cu_tsv_6pct", 0.06, 1.5e-8, 10.),
    ] {
        let v = solve_stack(
            &Stack {
                tsv_area_frac,
                tbr_m2k_w,
                beol_bond_thick_um,
                ..nominal
            },
            6,
        )?;
        cases[name] = json!({
            "converged": true,
            "runaway": false,
            "r_bond_k_mm2_per_w": v.r_bond_k_mm2_per_w,
            "max_dt_k": v.max_dt_k,
            "vertical_grad_dt_k": v.tier_mean_dt_k[9] - v.tier_mean_dt_k[0],
            "tier_detune_spread_ppm": v.tier_detune_spread_ppm,
            "max_abs_detune_ppm": v.max_abs_detune_ppm,
            "lock_margin_rel": v.lock_margin_rel,
            "lock_margin_abs": v.lock_margin_abs
        });
    }
    Ok(json!({
        "uniform_8tier_fem_top_dt_k": u.tier_mean_dt_k[7],
        "uniform_8tier_lumped_top_dt_k": top,
        "uniform_1d_max_err_pct": worst,
        "thermal_mesh_convergence": {
            "max_dt_mesh_err_pct": dt,
            "detune_mesh_err_pct": det,
            "max_mesh_err_pct": dt.max(det)
        },
        "runaway_fail_closed_probe": {
            "converged": false,
            "runaway": true
        },
        "bond_resistance_sensitivity": cases
    }))
}
