from __future__ import annotations

import os
from concurrent.futures import ProcessPoolExecutor

import numpy as np

from .coil_catalog import CORES, MATERIALS
from .coil_fem import CoilDesign, check_rm_window_fit
from .coil_validate import solve_coil_fem
from .fasthenry import DEFAULT_FASTHENRY_BIN
from .interposer_em import InterposerCoilDesign, solve_interposer_coil_sweep
from .thermal_3d_fem import StackThermalDesign, solve_stack_thermal_fem

COIL_CORE_LIST = ("RM6I", "RM8I", "RM10I")
COIL_MAT_LIST = ("fair_rite_67", "ferroxcube_4c65", "ferroxcube_3f4")


def _worker_nice() -> None:
    try:
        os.nice(19)
    except OSError:
        pass


def _lhs(n: int, dims: int, rng: np.random.Generator) -> np.ndarray:
    out = np.empty((n, dims), dtype=np.float64)
    for d in range(dims):
        perm = rng.permutation(n)
        u = rng.uniform(0.0, 1.0, size=n)
        out[:, d] = (perm + u) / float(n)
    return out


def coil_feature_vector(design: CoilDesign) -> list[float]:
    core_i = COIL_CORE_LIST.index(design.core_name)
    mat_i = COIL_MAT_LIST.index(design.material_name)
    core = CORES[design.core_name]
    mat = MATERIALS[design.material_name]
    _, n_layers_int, _, _, _, axial_used, _ = check_rm_window_fit(design, core)
    return [
        float(core_i),
        float(mat_i),
        float(design.turns),
        float(design.air_gap_mm),
        float(design.strand_diam_mm),
        float(design.strands),
        float(design.standoff_mm),
        float(design.bobbin_sections),
        core.ae_mm2,
        core.le_mm,
        core.bobbin_r_in_mm,
        core.usable_bobbin_h_mm(design.bobbin_sections),
        mat.mu_i,
        mat.tan_delta_over_mui_1mhz,
        float(max(1, n_layers_int)),
        axial_used * 1.0e3,
    ]


def _eval_coil_row(
    row: tuple[int, int, int, float, float, int, float, int],
) -> tuple[list[float], list[float]] | None:
    core_i, mat_i, turns, gap_mm, strand_mm, strands, standoff_mm, sec = row
    cname = COIL_CORE_LIST[core_i]
    mname = COIL_MAT_LIST[mat_i]
    core = CORES[cname]
    design = CoilDesign(
        core_name=cname,
        material_name=mname,
        turns=turns,
        air_gap_mm=gap_mm,
        strand_diam_mm=strand_mm,
        strands=strands,
        standoff_mm=standoff_mm,
        freq_hz=1.0e6,
        bobbin_sections=sec,
    )
    fits, _, _, _, _, _, _ = check_rm_window_fit(design, core)
    if not fits:
        return None
    res = solve_coil_fem(design)
    if (
        (not res.fits_window)
        or (not res.thermal_converged)
        or res.thermal_runaway
        or res.srf_mhz <= 2.0
        or res.q_eff <= 5.0
    ):
        return None
    x = coil_feature_vector(design)
    y = [
        res.l_uh,
        res.r_ac_cu_ohm,
        res.r_core_ohm,
        res.c_par_pf,
        res.r_total_ohm,
        res.q_eff,
        res.srf_mhz,
        res.fill_factor,
    ]
    return x, y


def generate_coil_dataset(
    n_samples: int = 640,
    workers: int = 3,
    seed: int = 202611,
) -> tuple[np.ndarray, np.ndarray]:
    rng = np.random.default_rng(seed)
    tasks: list[tuple[int, int, int, float, float, int, float, int]] = []
    while len(tasks) < int(n_samples * 1.4):
        u = _lhs(n_samples, 8, rng)
        for k in range(n_samples):
            core_i = min(2, int(u[k, 0] * 3.0))
            core = CORES[COIL_CORE_LIST[core_i]]
            mat_i = min(2, int(u[k, 1] * 3.0))
            t_max = 52.0 if core_i == 0 else (92.0 if core_i == 1 else 108.0)
            turns = int(round(14.0 + u[k, 2] * (t_max - 14.0)))
            gap_mm = float(0.18 + u[k, 3] * (core.max_gap_mm - 0.18))
            strand_mm = float(0.0315 + u[k, 4] * (0.064 - 0.0315))
            strands = int(round(18.0 + u[k, 5] * 92.0))
            standoff_mm = float(0.15 + u[k, 6] * 0.95)
            sec = (
                1 if u[k, 7] < 0.22 else (3 if (core_i == 2 and u[k, 7] >= 0.68) else 2)
            )
            d_try = CoilDesign(
                COIL_CORE_LIST[core_i],
                COIL_MAT_LIST[mat_i],
                turns,
                gap_mm,
                strand_mm,
                strands,
                standoff_mm,
                1.0e6,
                bobbin_sections=sec,
            )
            fits, _, _, _, _, _, _ = check_rm_window_fit(d_try, core)
            if fits:
                tasks.append(
                    (core_i, mat_i, turns, gap_mm, strand_mm, strands, standoff_mm, sec)
                )
                if len(tasks) >= int(n_samples * 1.4):
                    break

    xs: list[list[float]] = []
    ys: list[list[float]] = []
    with ProcessPoolExecutor(
        max_workers=max(1, workers), initializer=_worker_nice
    ) as pool:
        for item in pool.map(_eval_coil_row, tasks):
            if item is not None:
                xs.append(item[0])
                ys.append(item[1])
                if len(xs) >= n_samples:
                    break
    return np.asarray(xs, dtype=np.float64), np.asarray(ys, dtype=np.float64)


def _eval_interposer_geom(
    row: tuple[float, float, float, float, float, float, float, str],
) -> list[tuple[list[float], list[float]]]:
    od, tw, sp, turns, cu_t, gl_t, ug, fh_bin = row
    design = InterposerCoilDesign(
        outer_diam_um=od,
        trace_w_um=tw,
        space_um=sp,
        turns=turns,
        cu_thick_um=cu_t,
        glass_thick_um=gl_t,
        underpass_gap_um=ug,
        tsv_diam_um=40.0,
        freq_hz=500.0e6,
        substrate="glass",
    )
    try:
        sweep = solve_interposer_coil_sweep(
            design, fmin_hz=2.5e8, fmax_hz=1.0e9, ndec=5.0, fasthenry_bin=fh_bin
        )
    except (ValueError, RuntimeError):
        return []
    out: list[tuple[list[float], list[float]]] = []
    for f_hz, res in sweep:
        f_ghz = f_hz * 1.0e-9
        if res.q_factor <= 5.0 or res.srf_ghz <= 1.35 * f_ghz:
            continue
        c_s_ff = res.c_ov_ff + res.c_tt_ff
        x = [od, tw, sp, turns, cu_t, gl_t, ug, f_ghz]
        y = [
            res.l_peec_nh,
            res.r_peec_ohm,
            res.c_sub_ff,
            c_s_ff,
            res.l_eff_nh,
            res.r_eff_ohm,
            res.q_factor,
            res.srf_ghz,
        ]
        out.append((x, y))
    return out


def generate_interposer_dataset(
    n_geoms: int = 85,
    workers: int = 3,
    seed: int = 202612,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> tuple[np.ndarray, np.ndarray]:
    rng = np.random.default_rng(seed)
    tasks: list[tuple[float, float, float, float, float, float, float, str]] = []
    while len(tasks) < int(n_geoms * 1.15):
        u = _lhs(n_geoms, 7, rng)
        for k in range(n_geoms):
            od = float(800.0 + u[k, 0] * 1300.0)
            tw = float(32.0 + u[k, 1] * 116.0)
            sp = float(14.0 + u[k, 2] * 34.0)
            turns = float(round((1.5 + u[k, 3] * 2.75) * 4.0) / 4.0)
            cu_t = float(10.0 + u[k, 4] * 18.0)
            gl_t = float(220.0 + u[k, 5] * 300.0)
            ug = float(9.0 + u[k, 6] * 15.0)
            inner_d = od - 2.0 * turns * (tw + sp)
            if inner_d >= max(250.0, 3.5 * tw):
                tasks.append((od, tw, sp, turns, cu_t, gl_t, ug, fasthenry_bin))
                if len(tasks) >= int(n_geoms * 1.15):
                    break

    xs: list[list[float]] = []
    ys: list[list[float]] = []
    geoms_done = 0
    with ProcessPoolExecutor(
        max_workers=max(1, workers), initializer=_worker_nice
    ) as pool:
        for batch in pool.map(_eval_interposer_geom, tasks):
            if batch:
                geoms_done += 1
                for x, y in batch:
                    xs.append(x)
                    ys.append(y)
                if geoms_done >= n_geoms:
                    break
    return np.asarray(xs, dtype=np.float64), np.asarray(ys, dtype=np.float64)


def _eval_thermal_row(
    row: tuple[int, float, float, float, float, float, float, float, float],
) -> tuple[list[float], list[float], float]:
    tiers, si_t, bd_t, tsv_f, p_circ, p_act, q_ref, hot, h_sink = row
    design = StackThermalDesign(
        tiers=tiers,
        die_side_mm=10.0,
        si_thick_um=si_t,
        beol_bond_thick_um=bd_t,
        tsv_area_frac=tsv_f,
        p_circ_per_tier_w=p_circ,
        p_active_per_tier_w=p_act,
        q_tank_ref=q_ref,
        p_leak_ref_per_tier_w=0.14,
        hotspot_ratio=hot,
        h_sink_w_m2k=h_sink,
        ambient_c=25.0,
    )
    res = solve_stack_thermal_fem(design, n_xy=6)
    x = [float(tiers), si_t, bd_t, tsv_f, p_circ, p_act, q_ref, hot, h_sink]
    if not res.converged or res.runaway:
        y = [0.0] * 9
        return x, y, 0.0
    y = [
        res.tier_mean_dt_k[0],
        max(res.vertical_grad_dt_k, 1.0e-4),
        max(res.lateral_spread_dt_k, 1.0e-4),
        res.total_power_w,
        res.max_dt_k,
        res.tier_detune_spread_ppm,
        res.q_eff_min,
        res.lock_margin_rel,
        res.lock_margin_abs,
    ]
    return x, y, 1.0


def generate_thermal_dataset(
    n_samples: int = 440,
    workers: int = 3,
    seed: int = 202613,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    rng = np.random.default_rng(seed)
    u = _lhs(n_samples, 9, rng)
    tasks: list[tuple[int, float, float, float, float, float, float, float, float]] = []
    for k in range(n_samples):
        tiers = 8 + min(4, int(u[k, 0] * 5.0))
        si_t = float(15.0 + u[k, 1] * 35.0)
        bd_t = float(6.0 + u[k, 2] * 14.0)
        tsv_f = float(0.012 + u[k, 3] * 0.128)
        p_circ = float(12.0 + u[k, 4] * 28.0)
        p_act = float(0.8 + u[k, 5] * 2.6)
        q_ref = float(48.0 + u[k, 6] * 44.0)
        hot = float(1.30 + u[k, 7] * 1.50)
        h_sink = float(5500.0 + u[k, 8] * 17500.0)
        tasks.append((tiers, si_t, bd_t, tsv_f, p_circ, p_act, q_ref, hot, h_sink))

    xs: list[list[float]] = []
    ys: list[list[float]] = []
    stables: list[float] = []
    with ProcessPoolExecutor(
        max_workers=max(1, workers), initializer=_worker_nice
    ) as pool:
        for x, y, st in pool.map(_eval_thermal_row, tasks):
            xs.append(x)
            ys.append(y)
            stables.append(st)
    return (
        np.asarray(xs, dtype=np.float64),
        np.asarray(ys, dtype=np.float64),
        np.asarray(stables, dtype=np.float64),
    )
