from __future__ import annotations

import math

import numpy as np

from .thermal_3d_fem import (
    CU_K_W_MK,
    StackThermalDesign,
    _k_si_w_mk,
    bond_k_xy_z,
    solve_stack_thermal_fem,
)


def verify_thermal_mesh_convergence() -> dict[str, float]:
    d = StackThermalDesign(
        tiers=10,
        tsv_area_frac=0.05,
        p_circ_per_tier_w=24.0,
        p_active_per_tier_w=1.5,
        hotspot_ratio=2.0,
        h_sink_w_m2k=15000.0,
    )
    r6 = solve_stack_thermal_fem(d, n_xy=6)
    r10 = solve_stack_thermal_fem(d, n_xy=10)
    dt_err = abs(r6.max_dt_k - r10.max_dt_k) / max(r10.max_dt_k, 1.0e-9) * 100.0
    det_err = (
        abs(r6.tier_detune_spread_ppm - r10.tier_detune_spread_ppm)
        / max(r10.tier_detune_spread_ppm, 1.0e-9)
        * 100.0
    )
    return {
        "max_dt_mesh_err_pct": round(dt_err, 4),
        "detune_mesh_err_pct": round(det_err, 4),
        "max_mesh_err_pct": round(max(dt_err, det_err), 4),
    }


def validate_thermal_vs_1d_lumped() -> dict[str, object]:
    uniform = StackThermalDesign(
        tiers=8,
        die_side_mm=10.0,
        si_thick_um=30.0,
        beol_bond_thick_um=12.0,
        tsv_area_frac=0.05,
        p_circ_per_tier_w=20.0,
        p_active_per_tier_w=1.5,
        q_tank_ref=80.0,
        p_leak_ref_per_tier_w=0.0,
        hotspot_ratio=1.0,
        h_sink_w_m2k=10000.0,
        ambient_c=25.0,
    )
    fem_res = solve_stack_thermal_fem(uniform, n_xy=4)
    area = (uniform.die_side_mm * 1.0e-3) ** 2
    _, k_bd_z = bond_k_xy_z(uniform.tsv_area_frac, uniform.beol_bond_thick_um * 1.0e-6)
    k_si_avg = float(_k_si_w_mk(np.array([25.0 + fem_res.max_dt_k * 0.5]))[0])
    r_sink = 1.0 / (uniform.h_sink_w_m2k * area) + 150.0e-6 / (CU_K_W_MK * area)
    r_si = (uniform.si_thick_um * 1.0e-6) / (k_si_avg * area)
    r_bd = (uniform.beol_bond_thick_um * 1.0e-6) / (k_bd_z * area)
    p_tier = fem_res.total_power_w / float(uniform.tiers)
    dt_lumped: list[float] = []
    t_acc = 0.0
    for k in range(uniform.tiers):
        heat_below = (uniform.tiers - k) * p_tier
        t_acc += heat_below * (r_sink + 0.5 * r_si if k == 0 else r_bd + r_si)
        dt_lumped.append(t_acc)
    max_err_pct = max(
        abs(a - b) / max(b, 1.0e-6) * 100.0
        for a, b in zip(fem_res.tier_mean_dt_k, dt_lumped)
    )
    runaway_probe = solve_stack_thermal_fem(
        StackThermalDesign(
            tiers=12,
            hotspot_ratio=2.8,
            tsv_area_frac=0.02,
            p_circ_per_tier_w=35.0,
            p_active_per_tier_w=3.0,
            p_leak_ref_per_tier_w=0.25,
            h_sink_w_m2k=6000.0,
        ),
        n_xy=6,
    )
    bond_cases = {}
    for label, tsv_f, tbr, bd_um in [
        ("microbump_underfill_1pct", 0.01, 5.0e-8, 20.0),
        ("hybrid_bond_2pct", 0.02, 2.5e-8, 12.0),
        ("dense_cu_tsv_6pct", 0.06, 1.5e-8, 10.0),
    ]:
        r_b = solve_stack_thermal_fem(
            StackThermalDesign(
                tiers=10,
                beol_bond_thick_um=bd_um,
                tsv_area_frac=tsv_f,
                tbr_m2k_w=tbr,
                p_circ_per_tier_w=24.0,
                p_active_per_tier_w=1.5,
                hotspot_ratio=2.0,
                h_sink_w_m2k=15000.0,
            ),
            n_xy=6,
        )
        bond_cases[label] = {
            "converged": r_b.converged,
            "runaway": r_b.runaway,
            "r_bond_k_mm2_per_w": round(r_b.r_bond_k_mm2_per_w, 3),
            "max_dt_k": round(r_b.max_dt_k, 2),
            "vertical_grad_dt_k": round(r_b.vertical_grad_dt_k, 2),
            "tier_detune_spread_ppm": round(r_b.tier_detune_spread_ppm, 1),
            "max_abs_detune_ppm": round(r_b.max_abs_detune_ppm, 1),
            "lock_margin_rel": round(r_b.lock_margin_rel, 2),
            "lock_margin_abs": round(r_b.lock_margin_abs, 2),
        }
    return {
        "uniform_8tier_fem_top_dt_k": round(fem_res.tier_mean_dt_k[-1], 4),
        "uniform_8tier_lumped_top_dt_k": round(dt_lumped[-1], 4),
        "uniform_1d_max_err_pct": round(max_err_pct, 3),
        "thermal_mesh_convergence": verify_thermal_mesh_convergence(),
        "runaway_fail_closed_probe": {
            "converged": runaway_probe.converged,
            "runaway": runaway_probe.runaway,
            "lock_margin_rel": runaway_probe.lock_margin_rel,
            "lock_margin_abs": runaway_probe.lock_margin_abs,
            "detune_spread_is_nan": math.isnan(runaway_probe.tier_detune_spread_ppm),
            "max_abs_detune_is_nan": math.isnan(runaway_probe.max_abs_detune_ppm),
            "max_dt_k": round(runaway_probe.max_dt_k, 2),
        },
        "bond_resistance_sensitivity": bond_cases,
    }
