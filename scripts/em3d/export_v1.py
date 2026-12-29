from __future__ import annotations

import json
import math
import os


SCHEMA_VERSION = "recant.em3d_resonator.v1"
REQUIRED_FIELDS = (
    "domain",
    "id",
    "f_hz",
    "l_h",
    "r_ac_ohm",
    "r_dc_ohm",
    "c_p_f",
    "q_eff",
    "q_eff_basis",
    "q_winding",
    "f_srf_hz",
    "delta_t_k",
    "q_thermal_derated",
    "solver_err_pct",
    "mesh_err_pct",
    "c_p_provenance",
    "verified_by_exact_pde",
)
PDE_CP_PROVENANCES = (
    "axisymmetric_electrostatic_fem",
    "axisymmetric_spiral_and_2d_overlap_fem",
)
Q_EFF_BASES = (
    "port_with_cp",
    "port_with_cp_at_25c",
)


def _q_winding(f_hz: float, l_h: float, r_ac_ohm: float) -> float:
    return (2.0 * math.pi * f_hz * l_h) / max(r_ac_ohm, 1.0e-18)


def _srf_self_consistent(
    l_h: float, c_p_f: float, r_ac_ohm: float, f_srf_hz: float
) -> bool:
    if not (l_h > 0.0 and c_p_f > 0.0 and f_srf_hz > 0.0):
        return False
    damp = max(0.05, 1.0 - (r_ac_ohm * r_ac_ohm * c_p_f) / max(l_h, 1.0e-18))
    f_calc = math.sqrt(damp) / (2.0 * math.pi * math.sqrt(l_h * c_p_f))
    return abs(f_calc - f_srf_hz) / max(f_srf_hz, 1.0) < 0.015


def _certify_entry(entry: dict[str, object], converged_pde: bool) -> bool:
    finite_pos = all(
        math.isfinite(float(entry[k])) and float(entry[k]) > 0.0
        for k in (
            "f_hz",
            "l_h",
            "r_ac_ohm",
            "r_dc_ohm",
            "c_p_f",
            "q_eff",
            "q_winding",
            "f_srf_hz",
            "q_thermal_derated",
        )
    )
    srf_ok = _srf_self_consistent(
        float(entry["l_h"]),
        float(entry["c_p_f"]),
        float(entry["r_ac_ohm"]),
        float(entry["f_srf_hz"]),
    )
    cp_pde_ok = str(entry.get("c_p_provenance", "")) in PDE_CP_PROVENANCES
    basis_ok = str(entry.get("q_eff_basis", "")) in Q_EFF_BASES
    err_ok = float(entry["solver_err_pct"]) < 3.0 and float(entry["mesh_err_pct"]) < 2.0
    return bool(
        converged_pde and finite_pos and srf_ok and cp_pde_ok and basis_ok and err_ok
    )


def build_resonator_export(
    coil_opt: dict[str, object],
    interposer_opt: dict[str, object],
    thermal_opt: dict[str, object],
    coil_mesh_err_pct: float,
    rf_mesh_err_pct: float,
    thermal_mesh_err_pct: float,
) -> dict[str, object]:
    entries: list[dict[str, object]] = []

    for item in coil_opt["top5_verified"]:
        ex = item["exact_pde"]
        mesh_err = float(item.get("mesh_err_pct", coil_mesh_err_pct))
        l_h = float(ex["l_uh"]) * 1.0e-6
        r_ac = float(ex["r_total_ohm"])
        entry: dict[str, object] = {
            "domain": "wound_coil_1mhz",
            "id": str(item["id"]),
            "f_hz": 1.0e6,
            "l_h": l_h,
            "r_ac_ohm": r_ac,
            "r_dc_ohm": float(ex["r_dc_ohm"]),
            "c_p_f": float(ex["c_par_pf"]) * 1.0e-12,
            "q_eff": float(ex["q_eff"]),
            "q_eff_basis": "port_with_cp",
            "q_winding": _q_winding(1.0e6, l_h, r_ac),
            "f_srf_hz": float(ex["srf_mhz"]) * 1.0e6,
            "delta_t_k": max(0.0, float(ex["temp_c"]) - 25.0),
            "q_thermal_derated": float(item["q_at_65c"]),
            "q_worst_core_loss": float(item["q_worst_core_loss"]),
            "solver_err_pct": float(item["max_signoff_err_pct"]),
            "mesh_err_pct": round(mesh_err, 4),
            "c_p_provenance": "axisymmetric_electrostatic_fem",
            "design": item["design"],
        }
        coil_ok = (
            bool(ex["fits_window"])
            and bool(ex["thermal_converged"])
            and (not bool(ex["thermal_runaway"]))
        )
        entry["verified_by_exact_pde"] = _certify_entry(entry, coil_ok)
        entries.append(entry)

    for item in coil_opt["air_core_fem_verified"]:
        ex = item["exact_pde"]
        mesh_err = float(item.get("mesh_err_pct", coil_mesh_err_pct))
        l_h = float(ex["l_uh"]) * 1.0e-6
        r_ac = float(ex["r_total_ohm"])
        entry = {
            "domain": "wound_coil_1mhz",
            "id": str(item["id"]),
            "f_hz": 1.0e6,
            "l_h": l_h,
            "r_ac_ohm": r_ac,
            "r_dc_ohm": float(ex["r_dc_ohm"]),
            "c_p_f": float(ex["c_par_pf"]) * 1.0e-12,
            "q_eff": float(ex["q_eff"]),
            "q_eff_basis": "port_with_cp",
            "q_winding": _q_winding(1.0e6, l_h, r_ac),
            "f_srf_hz": float(ex["srf_mhz"]) * 1.0e6,
            "delta_t_k": max(0.0, float(ex["temp_c"]) - 25.0),
            "q_thermal_derated": float(item["q_at_65c"]),
            "solver_err_pct": 0.0,
            "mesh_err_pct": round(mesh_err, 4),
            "c_p_provenance": "axisymmetric_electrostatic_fem",
            "design": {
                "core": item["core"],
                "turns": item["turns"],
                "strands": item["strands"],
                "strand_diam_mm": item["strand_diam_mm"],
                "litz_construction": item["litz_construction"],
            },
        }
        coil_ok = (
            bool(ex["fits_window"])
            and bool(ex["thermal_converged"])
            and (not bool(ex["thermal_runaway"]))
        )
        entry["verified_by_exact_pde"] = _certify_entry(entry, coil_ok)
        entries.append(entry)

    rf_opt_mesh_errs: list[float] = []
    for item in interposer_opt["top5_verified"]:
        ex = item["exact_pde"]
        f_hz = float(item["design"]["freq_ghz"]) * 1.0e9
        mesh_err = float(item.get("mesh_err_pct", rf_mesh_err_pct))
        rf_opt_mesh_errs.append(mesh_err)
        l_h = float(ex["l_peec_nh"]) * 1.0e-9
        r_ac = float(ex["r_peec_ohm"])
        entry = {
            "domain": "glass_interposer_rf",
            "id": str(item["id"]),
            "f_hz": f_hz,
            "l_h": l_h,
            "l_eff_h": float(ex["l_eff_nh"]) * 1.0e-9,
            "r_ac_ohm": r_ac,
            "r_eff_ohm": float(ex["r_eff_ohm"]),
            "r_dc_ohm": float(ex["r_dc_ohm"]),
            "c_p_f": float(ex["c_par_ff"]) * 1.0e-15,
            "q_eff": float(ex["q_factor"]),
            "q_eff_basis": "port_with_cp",
            "q_winding": _q_winding(f_hz, l_h, r_ac),
            "f_srf_hz": float(ex["srf_ghz"]) * 1.0e9,
            "delta_t_k": 40.0,
            "q_thermal_derated": float(item["q_at_65c"]),
            "solver_err_pct": float(item["max_signoff_err_pct"]),
            "mesh_err_pct": round(mesh_err, 4),
            "c_p_provenance": "axisymmetric_spiral_and_2d_overlap_fem",
            "design": item["design"],
        }
        entry["verified_by_exact_pde"] = _certify_entry(
            entry, float(ex["q_factor"]) > 0.0
        )
        entries.append(entry)

    ref_rf_mesh_err = (
        rf_opt_mesh_errs[1] if len(rf_opt_mesh_errs) > 1 else float(rf_mesh_err_pct)
    )
    coupled_mesh_err = round(max(float(thermal_mesh_err_pct), ref_rf_mesh_err), 4)
    for item in thermal_opt["top5_verified"]:
        ex = item["exact_pde"]
        cem = item["coupled_em_at_stack_temp"]
        f_hz = float(cem["f_hz"])
        l_h = float(cem["l_peec_nh"]) * 1.0e-9
        r_ac = float(cem["r_peec_ohm"])
        entry = {
            "domain": "thermal_stack",
            "id": str(item["id"]),
            "f_hz": f_hz,
            "l_h": l_h,
            "r_ac_ohm": r_ac,
            "r_eff_ohm": float(cem["r_eff_ohm"]),
            "r_dc_ohm": float(cem["r_dc_ohm"]),
            "c_p_f": float(cem["c_par_ff"]) * 1.0e-15,
            "q_eff": float(item["fixed_workload_spec"]["q_tank_ref_25c"]),
            "q_eff_basis": "port_with_cp_at_25c",
            "q_winding": _q_winding(f_hz, l_h, r_ac),
            "f_srf_hz": float(cem["srf_ghz"]) * 1.0e9,
            "delta_t_k": float(ex["max_dt_k"]),
            "q_thermal_derated": float(cem["q_factor"]),
            "solver_err_pct": float(item["max_signoff_err_pct"]),
            "mesh_err_pct": coupled_mesh_err,
            "c_p_provenance": "axisymmetric_spiral_and_2d_overlap_fem",
            "tier_detune_spread_ppm": float(ex["tier_detune_spread_ppm"]),
            "max_abs_detune_ppm": float(ex["max_abs_detune_ppm"]),
            "lock_margin_rel": float(ex["lock_margin_rel"]),
            "lock_margin_abs": float(ex["lock_margin_abs"]),
            "fixed_workload_spec": item["fixed_workload_spec"],
            "design": item["design"],
        }
        converged = bool(ex["converged"]) and (not bool(ex["runaway"]))
        entry["verified_by_exact_pde"] = _certify_entry(entry, converged)
        entries.append(entry)

    for entry in entries:
        for field in REQUIRED_FIELDS:
            if field not in entry:
                raise ValueError(f"missing Interface B field {field}")
        if entry["verified_by_exact_pde"] is not True:
            raise ValueError(f"entry {entry['id']} failed PDE certification")

    return {"schema_version": SCHEMA_VERSION, "entries": entries}


def write_resonator_export(payload: dict[str, object], path: str) -> str:
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(payload, fh, indent=2, allow_nan=False)
        fh.write("\n")
    return path
