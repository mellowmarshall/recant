from __future__ import annotations

import math

import numpy as np

from .coil_cap_fem import solve_air_winding_cap_fem
from .coil_catalog import CORES, CoreSpec, copper_sigma_s_per_m
from .coil_fem import (
    COIL_CONVERGE_TOL_C,
    COIL_T_RUNAWAY_C,
    CoilDesign,
    CoilResult,
    _mesh_coords_1d,
    _skin_and_prox_factors,
    _solve_axisym_fem,
    solve_rm_coil,
)
from .fasthenry import DEFAULT_FASTHENRY_BIN, solve_air_solenoid_peec


def solve_air_solenoid_fem(
    design: CoilDesign,
    core: CoreSpec,
    mesh_div: int = 14,
    cap_mesh_scale: float = 1.25,
) -> CoilResult:
    bundle_d = design.strand_diam_mm * 1.0e-3 * math.sqrt(design.strands / 0.58) * 1.15
    r_mean = design.air_radius_mm * 1.0e-3
    w_len = design.air_length_mm * 1.0e-3
    turns_per_layer = max(1, int(math.floor(w_len / max(bundle_d, 1.0e-5))))
    n_layers_int = max(1, int(math.ceil(design.turns / float(turns_per_layer))))
    radial_build = bundle_d + max(0, n_layers_int - 1) * 0.866 * bundle_d
    r_in = max(1.0e-3, r_mean - 0.5 * radial_build)
    r_w_out = r_in + radial_build
    z_w_half = 0.5 * w_len
    r_far = max(r_w_out * 3.8, w_len * 2.5)
    z_far = max(w_len * 2.8, r_w_out * 3.5)
    xs = _mesh_coords_1d([0.0, r_in, r_w_out, r_far], max_h=r_w_out / float(mesh_div))
    zs = _mesh_coords_1d(
        [0.0, z_w_half, z_far], max_h=max(z_w_half, r_w_out) / float(mesh_div)
    )
    a_wind = (r_w_out - r_in) * (2.0 * z_w_half)
    j_val = float(design.turns) / a_wind

    def mu_one(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        return np.ones_like(r)

    def zero_mask(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        return np.zeros_like(r)

    def win_mask(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        return ((r >= r_in) & (r <= r_w_out) & (z <= z_w_half)).astype(np.float64)

    def j_fn(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        return j_val * win_mask(r, z)

    l_h, int_h2_vol, _, _ = _solve_axisym_fem(xs, zs, mu_one, j_fn, win_mask, zero_mask)
    mean_r = 0.5 * (r_in + r_w_out)
    l_wire = 2.0 * math.pi * mean_r * design.turns
    footprint = (2.0 * r_w_out * 1.0e3) ** 2
    fill = (
        design.turns
        * design.strands
        * 0.25
        * math.pi
        * ((design.strand_diam_mm * 1.0e-3) ** 2)
    ) / a_wind
    c_par_pf = solve_air_winding_cap_fem(
        design.turns, r_in, w_len, bundle_d, mesh_scale=cap_mesh_scale
    )

    temp_c = design.ambient_c
    result: CoilResult | None = None
    for _ in range(1, 15):
        sigma = copper_sigma_s_per_m(temp_c)
        rho = 1.0 / sigma
        d_s = design.strand_diam_mm * 1.0e-3
        cu_strand_a = 0.25 * math.pi * d_s * d_s
        r_dc = rho * l_wire / (design.strands * cu_strand_a)
        fr, gr = _skin_and_prox_factors(d_s, design.freq_hz, sigma)
        r_prox_ext = (
            (4.0 * math.pi * rho * gr)
            * ((design.turns * design.strands) / a_wind)
            * int_h2_vol
        )
        r_bundle = 0.5 * bundle_d
        h2_int_avg = (1.0 / (8.0 * math.pi * math.pi * r_bundle * r_bundle)) * max(
            0.0, 1.0 - 1.0 / design.strands
        )
        r_prox_int = (4.0 * math.pi * rho * gr) * (design.strands * l_wire) * h2_int_avg
        r_ac = r_dc * fr + r_prox_ext + r_prox_int

        omega = 2.0 * math.pi * design.freq_hz
        c_par_f = c_par_pf * 1.0e-12
        r_diel = ((omega * l_h) ** 2) * (
            omega * c_par_f * max(0.0, design.tan_delta_ins)
        )
        r_tot = r_ac + r_diel
        i_rms = design.v_ac_rms_v / max(omega * l_h, 1.0e-6)
        damp = max(0.05, 1.0 - (r_tot * r_tot * c_par_f) / max(l_h, 1.0e-18))
        srf_hz = math.sqrt(damp) / (2.0 * math.pi * math.sqrt(l_h * c_par_f))
        f_ratio2 = (design.freq_hz / srf_hz) ** 2
        q_cu = (omega * l_h) / max(r_ac, 1.0e-12)
        q_eff = max(0.0, (omega * l_h / max(r_tot, 1.0e-12)) * (1.0 - f_ratio2))
        p_loss_w = i_rms * i_rms * r_tot
        new_temp = design.ambient_c + core.r_th_core_k_per_w * p_loss_w
        runaway = (not math.isfinite(new_temp)) or (new_temp >= COIL_T_RUNAWAY_C)
        converged = (not runaway) and (abs(new_temp - temp_c) < COIL_CONVERGE_TOL_C)
        result = CoilResult(
            l_uh=l_h * 1.0e6,
            r_dc_ohm=r_dc,
            r_ac_cu_ohm=r_ac,
            r_core_ohm=0.0,
            r_diel_ohm=r_diel,
            r_total_ohm=r_tot,
            q_cu=q_cu,
            q_core=1.0e9,
            q_eff=q_eff,
            c_par_pf=c_par_pf,
            srf_mhz=srf_hz * 1.0e-6,
            i_rms_ma=i_rms * 1.0e3,
            b_peak_mt=0.0,
            p_loss_mw=p_loss_w * 1.0e3,
            temp_c=new_temp,
            thermal_converged=converged,
            thermal_runaway=runaway,
            fill_factor=fill,
            fringing_factor=1.0,
            footprint_mm2=footprint,
            mu_eff=1.0,
            n_layers_int=n_layers_int,
            radial_build_mm=radial_build * 1.0e3,
            radial_margin_mm=max(0.0, (r_mean - radial_build) * 1.0e3),
            fits_window=True,
        )
        if runaway or converged:
            break
        temp_c = new_temp
    assert result is not None
    return result


def solve_coil_fem(
    design: CoilDesign, mesh_div: int = 44, cap_mesh_scale: float = 1.25
) -> CoilResult:
    core = CORES[design.core_name]
    if core.kind == "rm_ferrite":
        return solve_rm_coil(design, mesh_div=mesh_div, cap_mesh_scale=cap_mesh_scale)
    return solve_air_solenoid_fem(
        design, core, mesh_div=max(14, mesh_div // 3), cap_mesh_scale=cap_mesh_scale
    )


def measure_coil_mesh_error(
    design: CoilDesign, std_res: CoilResult | None = None
) -> dict[str, float]:
    c_std = (
        std_res
        if std_res is not None
        else solve_coil_fem(design, mesh_div=44, cap_mesh_scale=1.25)
    )
    c_fine = solve_coil_fem(design, mesh_div=68, cap_mesh_scale=2.0)
    l_err = abs(c_std.l_uh - c_fine.l_uh) / max(c_fine.l_uh, 1.0e-12) * 100.0
    r_err = (
        abs(c_std.r_total_ohm - c_fine.r_total_ohm)
        / max(c_fine.r_total_ohm, 1.0e-12)
        * 100.0
    )
    c_err = (
        abs(c_std.c_par_pf - c_fine.c_par_pf) / max(c_fine.c_par_pf, 1.0e-12) * 100.0
    )
    q_err = abs(c_std.q_eff - c_fine.q_eff) / max(c_fine.q_eff, 1.0e-12) * 100.0
    srf_err = abs(c_std.srf_mhz - c_fine.srf_mhz) / max(c_fine.srf_mhz, 1.0e-12) * 100.0
    return {
        "l_mesh_err_pct": round(l_err, 4),
        "r_mesh_err_pct": round(r_err, 4),
        "c_mesh_err_pct": round(c_err, 4),
        "q_mesh_err_pct": round(q_err, 4),
        "srf_mesh_err_pct": round(srf_err, 4),
        "max_mesh_err_pct": round(max(l_err, r_err, c_err, q_err, srf_err), 4),
    }


def verify_coil_mesh_convergence() -> dict[str, float]:
    d = CoilDesign(
        "RM8I", "ferroxcube_3f4", 44, 0.90, 0.0398, 45, 0.55, 1.0e6, bobbin_sections=2
    )
    return measure_coil_mesh_error(d)


def validate_coil_datasheets(
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, object]:
    ungapped_67 = solve_coil_fem(
        CoilDesign("RM6I", "fair_rite_67", 48, 0.0, 0.2546, 1, 0.0, 1.0e6)
    )
    gapped_4c65_nom = solve_coil_fem(
        CoilDesign(
            "RM8I",
            "ferroxcube_4c65",
            28,
            0.80,
            0.0398,
            60,
            0.60,
            1.0e6,
            bobbin_sections=2,
        )
    )
    gapped_4c65_worst = solve_coil_fem(
        CoilDesign(
            "RM8I",
            "ferroxcube_4c65",
            28,
            0.80,
            0.0398,
            60,
            0.60,
            1.0e6,
            bobbin_sections=2,
            worst_case_core_loss=True,
        )
    )
    gapped_3f4 = solve_coil_fem(
        CoilDesign(
            "RM8I",
            "ferroxcube_3f4",
            24,
            1.20,
            0.0398,
            60,
            0.60,
            1.0e6,
            bobbin_sections=2,
        )
    )
    low_b_3f4_95c = solve_coil_fem(
        CoilDesign(
            "RM6I",
            "ferroxcube_3f4",
            16,
            0.25,
            0.0398,
            45,
            0.40,
            2.5e6,
            v_ac_rms_v=1.0,
            ambient_c=95.0,
            bobbin_sections=2,
        )
    )
    high_b_3f4 = solve_coil_fem(
        CoilDesign(
            "RM6I",
            "ferroxcube_3f4",
            16,
            0.25,
            0.0398,
            45,
            0.40,
            2.5e6,
            v_ac_rms_v=150.0,
            ambient_c=95.0,
            bobbin_sections=2,
        )
    )
    runaway_coil = solve_coil_fem(
        CoilDesign(
            "RM8I",
            "ferroxcube_3f4",
            24,
            1.20,
            0.0398,
            60,
            0.60,
            1.0e6,
            v_ac_rms_v=500.0,
            ambient_c=95.0,
            bobbin_sections=2,
        )
    )

    air_fem = solve_coil_fem(
        CoilDesign(
            "AIR_SOLENOID",
            "air",
            22,
            0.0,
            0.2546,
            1,
            0.0,
            1.0e6,
            air_radius_mm=8.0,
            air_length_mm=14.0,
        )
    )
    air_fh = solve_air_solenoid_peec(
        mean_radius_mm=8.0,
        winding_len_mm=14.0,
        turns=22,
        wire_diam_mm=0.2546,
        freq_hz=1.0e6,
        fasthenry_bin=fasthenry_bin,
    )
    l_fh_uh = air_fh.l_h[0] * 1.0e6
    l_rel_err_pct = abs(air_fem.l_uh - l_fh_uh) / max(l_fh_uh, 1.0e-12) * 100.0

    rm6_3f4 = solve_coil_fem(
        CoilDesign("RM6I", "ferroxcube_3f4", 20, 0.0, 0.2546, 1, 0.0, 1.0e5)
    )
    rm8_3f4 = solve_coil_fem(
        CoilDesign("RM8I", "ferroxcube_3f4", 20, 0.0, 0.2546, 1, 0.0, 1.0e5)
    )
    al_rm6_fem = (rm6_3f4.l_uh * 1.0e3) / 400.0
    al_rm8_fem = (rm8_3f4.l_uh * 1.0e3) / 400.0
    al_rm6_ds = CORES["RM6I"].published_al_3f4_nh
    al_rm8_ds = CORES["RM8I"].published_al_3f4_nh
    al_rm6_err = abs(al_rm6_fem - al_rm6_ds) / al_rm6_ds * 100.0
    al_rm8_err = abs(al_rm8_fem - al_rm8_ds) / al_rm8_ds * 100.0

    return {
        "ungapped_fair_rite_67_rm6": ungapped_67.to_dict(),
        "gapped_ferroxcube_4c65_rm8_litz_nominal_65e6": gapped_4c65_nom.to_dict(),
        "gapped_ferroxcube_4c65_rm8_litz_worst_80e6": gapped_4c65_worst.to_dict(),
        "gapped_ferroxcube_3f4_rm8_litz": gapped_3f4.to_dict(),
        "steinmetz_high_b_3f4_check": {
            "core": "RM6I",
            "freq_mhz": 2.5,
            "ambient_c": 95.0,
            "v_ac_rms_v": 150.0,
            "b_peak_mt": round(high_b_3f4.b_peak_mt, 2),
            "temp_c": round(high_b_3f4.temp_c, 2),
            "thermal_converged": high_b_3f4.thermal_converged,
            "thermal_runaway": high_b_3f4.thermal_runaway,
            "r_core_low_b_95c_ohm": round(low_b_3f4_95c.r_core_ohm, 4),
            "r_core_high_b_95c_ohm": round(high_b_3f4.r_core_ohm, 4),
            "steinmetz_activated": (
                high_b_3f4.thermal_converged
                and (not high_b_3f4.thermal_runaway)
                and (high_b_3f4.r_core_ohm > low_b_3f4_95c.r_core_ohm * 2.0)
            ),
        },
        "coil_thermal_runaway_probe": {
            "core": "RM8I",
            "v_ac_rms_v": 500.0,
            "ambient_c": 95.0,
            "temp_c": round(runaway_coil.temp_c, 2),
            "thermal_converged": runaway_coil.thermal_converged,
            "thermal_runaway": runaway_coil.thermal_runaway,
        },
        "air_solenoid_fem_uh": round(air_fem.l_uh, 4),
        "air_solenoid_fasthenry_uh": round(l_fh_uh, 4),
        "air_solenoid_fem_vs_fasthenry_pct": round(l_rel_err_pct, 3),
        "rm6_3f4_al_datasheet_nh": al_rm6_ds,
        "rm6_3f4_al_fem_nh": round(al_rm6_fem, 2),
        "rm6_3f4_al_err_pct": round(al_rm6_err, 2),
        "rm8_3f4_al_datasheet_nh": al_rm8_ds,
        "rm8_3f4_al_fem_nh": round(al_rm8_fem, 2),
        "rm8_3f4_al_err_pct": round(al_rm8_err, 2),
        "coil_mesh_convergence": verify_coil_mesh_convergence(),
    }
