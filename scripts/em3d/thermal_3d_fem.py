from __future__ import annotations

import math
from dataclasses import asdict, dataclass

import numpy as np
from skfem import (
    Basis,
    BilinearForm,
    ElementHex1,
    FacetBasis,
    LinearForm,
    MeshHex,
    solve,
)

CU_K_W_MK = 385.0
OX_K_W_MK = 1.30
ALPHA_CU_PER_K = 0.00393
ALPHA_EPS_OX_PPM_K = 15.0
ALPHA_CJ_DEV_PPM_K = 220.0
ALPHA_CTE_SI_PPM_K = 2.6
ALPHA_CTE_CU_PPM_K = 16.5
T_RUNAWAY_C = 176.85
CONVERGE_TOL_K = 1.0e-4


@dataclass(frozen=True)
class StackThermalDesign:
    tiers: int = 10
    die_side_mm: float = 10.0
    si_thick_um: float = 30.0
    beol_bond_thick_um: float = 12.0
    tsv_area_frac: float = 0.06
    tbr_m2k_w: float = 1.5e-8
    p_circ_per_tier_w: float = 20.0
    p_active_per_tier_w: float = 1.5
    q_tank_ref: float = 65.0
    p_leak_ref_per_tier_w: float = 0.14
    t_double_k: float = 22.0
    hotspot_ratio: float = 2.0
    h_sink_w_m2k: float = 12000.0
    ambient_c: float = 25.0
    dev_cap_frac: float = 0.55
    injection_ratio: float = 0.08
    dual_sided_cooling: bool = False


@dataclass(frozen=True)
class StackThermalResult:
    tiers: int
    converged: bool
    runaway: bool
    tier_mean_dt_k: tuple[float, ...]
    tier_peak_dt_k: tuple[float, ...]
    tier_detune_ppm: tuple[float, ...]
    max_dt_k: float
    vertical_grad_dt_k: float
    lateral_spread_dt_k: float
    max_abs_detune_ppm: float
    tier_detune_spread_ppm: float
    adler_lock_half_ppm: float
    lock_margin_rel: float
    lock_margin_abs: float
    total_power_w: float
    leakage_power_w: float
    clock_loss_w: float
    q_eff_min: float
    iterations: int
    residual_k: float
    tsv_overhead_pct: float
    r_bond_k_mm2_per_w: float

    def to_dict(self) -> dict[str, object]:
        def _clean(val: float, digits: int | None = None) -> float | None:
            if not math.isfinite(val):
                return None
            return round(val, digits) if digits is not None else val

        d = asdict(self)
        d["tier_mean_dt_k"] = [_clean(v, 4) for v in self.tier_mean_dt_k]
        d["tier_peak_dt_k"] = [_clean(v, 4) for v in self.tier_peak_dt_k]
        d["tier_detune_ppm"] = [_clean(v, 2) for v in self.tier_detune_ppm]
        for k in (
            "max_dt_k",
            "max_abs_detune_ppm",
            "tier_detune_spread_ppm",
            "residual_k",
        ):
            d[k] = _clean(float(d[k]))
        return d


def _k_si_w_mk(temp_c: np.ndarray) -> np.ndarray:
    t_k = np.maximum(temp_c + 273.15, 220.0)
    return 148.0 * ((300.0 / t_k) ** 1.3)


def bond_k_xy_z(
    tsv_frac: float, t_bond_m: float, tbr_m2k_w: float = 1.5e-8
) -> tuple[float, float]:
    f = min(max(tsv_frac, 0.0), 0.45)
    k_cu_eff = 1.0 / (1.0 / CU_K_W_MK + tbr_m2k_w / max(t_bond_m, 1.0e-7))
    k_z = (1.0 - f) * OX_K_W_MK + f * k_cu_eff
    num = k_cu_eff + OX_K_W_MK + f * (k_cu_eff - OX_K_W_MK)
    den = k_cu_eff + OX_K_W_MK - f * (k_cu_eff - OX_K_W_MK)
    k_xy = OX_K_W_MK * (num / max(den, 1.0e-9))
    return k_xy, k_z


def _runaway_result(
    design: StackThermalDesign,
    last_max_dt: float,
    iters: int,
    residual: float,
    r_bond_k_mm2: float,
) -> StackThermalResult:
    zeros = tuple(0.0 for _ in range(design.tiers))
    nans = tuple(float("nan") for _ in range(design.tiers))
    return StackThermalResult(
        tiers=design.tiers,
        converged=False,
        runaway=True,
        tier_mean_dt_k=zeros,
        tier_peak_dt_k=zeros,
        tier_detune_ppm=nans,
        max_dt_k=float(last_max_dt),
        vertical_grad_dt_k=0.0,
        lateral_spread_dt_k=0.0,
        max_abs_detune_ppm=float("nan"),
        tier_detune_spread_ppm=float("nan"),
        adler_lock_half_ppm=0.0,
        lock_margin_rel=0.0,
        lock_margin_abs=0.0,
        total_power_w=0.0,
        leakage_power_w=0.0,
        clock_loss_w=0.0,
        q_eff_min=0.0,
        iterations=iters,
        residual_k=float(residual),
        tsv_overhead_pct=design.tsv_area_frac * 100.0,
        r_bond_k_mm2_per_w=r_bond_k_mm2,
    )


def solve_stack_thermal_fem(
    design: StackThermalDesign, n_xy: int = 6, max_iters: int = 80
) -> StackThermalResult:
    if not (1 <= design.tiers <= 16):
        raise ValueError("tiers must be in 1..16")
    half_l = 0.5 * design.die_side_mm * 1.0e-3
    t_si = design.si_thick_um * 1.0e-6
    t_bd = design.beol_bond_thick_um * 1.0e-6
    t_spreader = 150.0e-6

    xs = np.linspace(0.0, half_l, n_xy + 1)
    ys = np.linspace(0.0, half_l, n_xy + 1)
    z_list = [0.0, t_spreader]
    tier_z_bounds: list[tuple[float, float, float]] = []
    z_cur = t_spreader
    for _ in range(design.tiers):
        z_si_top = z_cur + t_si
        z_bd_top = z_si_top + t_bd
        tier_z_bounds.append((z_cur, z_si_top, z_bd_top))
        z_list.extend([z_si_top, z_bd_top])
        z_cur = z_bd_top
    zs = np.asarray(z_list, dtype=np.float64)

    mesh = MeshHex.init_tensor(xs, ys, zs)
    basis = Basis(mesh, ElementHex1(), intorder=2)
    bot_facets = mesh.facets_satisfying(lambda x: x[2] <= 1.0e-12)
    bot_basis = FacetBasis(mesh, ElementHex1(), facets=bot_facets, intorder=2)
    top_basis = None
    if design.dual_sided_cooling:
        top_facets = mesh.facets_satisfying(lambda x: x[2] >= z_cur - 1.0e-12)
        top_basis = FacetBasis(mesh, ElementHex1(), facets=top_facets, intorder=2)

    q_coords = np.asarray(basis.global_coordinates())
    xq, yq, zq = q_coords[0], q_coords[1], q_coords[2]
    in_spreader = zq < t_spreader
    tier_si_masks = [(zq >= z0) & (zq < z1) for z0, z1, _ in tier_z_bounds]
    tier_bd_masks = [(zq >= z1) & (zq <= z2) for _, z1, z2 in tier_z_bounds]

    hot_r = 0.45 * half_l
    in_hot = (xq <= hot_r) & (yq <= hot_r)
    hot_area_frac = (hot_r / half_l) ** 2
    base_scale = max(
        0.15,
        (1.0 - hot_area_frac * design.hotspot_ratio) / max(1.0 - hot_area_frac, 1.0e-6),
    )
    spatial_weight = np.where(in_hot, design.hotspot_ratio, base_scale)
    vol_quarter_tier = (half_l * half_l) * t_si
    w_mean = float(
        np.sum(spatial_weight * tier_si_masks[0] * basis.dx)
        / max(vol_quarter_tier, 1.0e-18)
    )
    spatial_weight = spatial_weight / max(w_mean, 1.0e-12)

    k_bd_xy, k_bd_z = bond_k_xy_z(
        design.tsv_area_frac, t_bd, tbr_m2k_w=design.tbr_m2k_w
    )
    r_bond_k_mm2 = (t_bd / k_bd_z) * 1.0e6

    @BilinearForm
    def a_cond(u, v, w_f):
        return w_f.k_xy * (u.grad[0] * v.grad[0] + u.grad[1] * v.grad[1]) + w_f.k_z * (
            u.grad[2] * v.grad[2]
        )

    @BilinearForm
    def a_robin(u, v, w_f):
        return w_f.h_val * u * v

    @LinearForm
    def l_src(v, w_f):
        return w_f.q_vol * v

    @LinearForm
    def l_robin(v, w_f):
        return w_f.h_val * w_f.t_amb * v

    A_bc = a_robin.assemble(bot_basis, h_val=design.h_sink_w_m2k)
    b_bc = l_robin.assemble(
        bot_basis, h_val=design.h_sink_w_m2k, t_amb=design.ambient_c
    )
    if top_basis is not None:
        h_top = 0.35 * design.h_sink_w_m2k
        A_bc = A_bc + a_robin.assemble(top_basis, h_val=h_top)
        b_bc = b_bc + l_robin.assemble(top_basis, h_val=h_top, t_amb=design.ambient_c)

    t_nodes = np.full(mesh.nvertices, design.ambient_c + 5.0, dtype=np.float64)
    residual = 1.0e9
    converged = False
    iters = 0
    area_full = (design.die_side_mm * 1.0e-3) ** 2
    vol_full_tier = area_full * t_si

    for it in range(1, max_iters + 1):
        iters = it
        t_max_now = float(np.max(t_nodes))
        if (not math.isfinite(t_max_now)) or t_max_now >= T_RUNAWAY_C:
            return _runaway_result(
                design,
                max(t_max_now - design.ambient_c, T_RUNAWAY_C - design.ambient_c),
                it,
                residual,
                r_bond_k_mm2,
            )

        t_q = np.asarray(basis.interpolate(t_nodes))
        k_si_q = _k_si_w_mk(t_q)
        k_xy = np.where(in_spreader, CU_K_W_MK, k_si_q)
        k_z = np.where(in_spreader, CU_K_W_MK, k_si_q)
        q_vol = np.zeros_like(t_q)

        for m_si, m_bd in zip(tier_si_masks, tier_bd_masks):
            k_xy = np.where(m_bd, k_bd_xy, k_xy)
            k_z = np.where(m_bd, k_bd_z, k_z)
            cu_fac = 1.0 + ALPHA_CU_PER_K * (t_q - design.ambient_c)
            q_loc = design.q_tank_ref / np.maximum(cu_fac, 0.5)
            eta_loc = np.exp(-2.0 * math.pi / np.maximum(q_loc, 1.0))
            p_clk_density = (
                (
                    design.p_circ_per_tier_w * (1.0 - eta_loc)
                    + design.p_active_per_tier_w
                )
                / vol_full_tier
            ) * spatial_weight
            p_leak_density = (
                design.p_leak_ref_per_tier_w
                * np.power(2.0, (t_q - design.ambient_c) / design.t_double_k)
                / vol_full_tier
            ) * spatial_weight
            q_vol = np.where(m_si, p_clk_density + p_leak_density, q_vol)

        A = a_cond.assemble(basis, k_xy=k_xy, k_z=k_z) + A_bc
        b = l_src.assemble(basis, q_vol=q_vol) + b_bc
        t_new = solve(A, b)
        if not np.all(np.isfinite(t_new)):
            return _runaway_result(
                design, T_RUNAWAY_C - design.ambient_c, it, float("inf"), r_bond_k_mm2
            )
        residual = float(np.max(np.abs(t_new - t_nodes)))
        t_max_new = float(np.max(t_new))
        if t_max_new >= T_RUNAWAY_C:
            return _runaway_result(
                design, t_max_new - design.ambient_c, it, residual, r_bond_k_mm2
            )
        t_nodes = 0.75 * t_new + 0.25 * t_nodes if it > 3 and residual > 0.5 else t_new
        if residual < CONVERGE_TOL_K:
            converged = True
            break

    if not converged:
        return _runaway_result(
            design,
            float(np.max(t_nodes) - design.ambient_c),
            iters,
            residual,
            r_bond_k_mm2,
        )

    t_q = np.asarray(basis.interpolate(t_nodes))
    tier_mean_dt: list[float] = []
    tier_peak_dt: list[float] = []
    tier_detune: list[float] = []
    total_clk_w = 0.0
    total_leak_w = 0.0
    q_eff_min = 1.0e9

    alpha_c_ppm = (
        (1.0 - design.dev_cap_frac) * ALPHA_EPS_OX_PPM_K
        + design.dev_cap_frac * ALPHA_CJ_DEV_PPM_K
        + ALPHA_CTE_SI_PPM_K
    )
    alpha_l_ppm = ALPHA_CTE_CU_PPM_K

    for k, (z0, z1, _) in enumerate(tier_z_bounds):
        m_si = tier_si_masks[k]
        w_vol = m_si * basis.dx
        vol_sum = float(np.sum(w_vol))
        t_mean = float(np.sum(t_q * w_vol) / max(vol_sum, 1.0e-18))
        n_mask = (mesh.p[2] >= z0 - 1.0e-12) & (mesh.p[2] <= z1 + 1.0e-12)
        t_peak = float(np.max(t_nodes[n_mask]))
        dt_mean = t_mean - design.ambient_c
        dt_peak = t_peak - design.ambient_c
        tier_mean_dt.append(dt_mean)
        tier_peak_dt.append(dt_peak)

        cu_fac = 1.0 + ALPHA_CU_PER_K * dt_mean
        q_k = design.q_tank_ref / max(cu_fac, 0.5)
        q_eff_min = min(q_eff_min, q_k)
        q_pull_ppm = (
            -1.0 / (8.0 * q_k * q_k)
            + 1.0 / (8.0 * design.q_tank_ref * design.q_tank_ref)
        ) * 1.0e6
        df_ppm = -0.5 * (alpha_l_ppm + alpha_c_ppm) * dt_mean + q_pull_ppm
        tier_detune.append(df_ppm)

        cu_q = 1.0 + ALPHA_CU_PER_K * (t_q - design.ambient_c)
        eta_q = np.exp(-2.0 * math.pi / np.maximum(design.q_tank_ref / cu_q, 1.0))
        clk_q = (
            (design.p_circ_per_tier_w * (1.0 - eta_q) + design.p_active_per_tier_w)
            / vol_full_tier
        ) * spatial_weight
        leak_q = (
            design.p_leak_ref_per_tier_w
            * np.power(2.0, (t_q - design.ambient_c) / design.t_double_k)
            / vol_full_tier
        ) * spatial_weight
        total_clk_w += 4.0 * float(np.sum(clk_q * w_vol))
        total_leak_w += 4.0 * float(np.sum(leak_q * w_vol))

    max_dt = max(tier_peak_dt)
    vert_grad = tier_mean_dt[-1] - tier_mean_dt[0]
    lat_spread = max(p - m for p, m in zip(tier_peak_dt, tier_mean_dt))
    detune_spread = max(tier_detune) - min(tier_detune)
    max_abs_det = max(abs(v) for v in tier_detune)
    adler_half_ppm = (design.injection_ratio / (2.0 * max(q_eff_min, 1.0))) * 1.0e6
    lock_margin_rel = adler_half_ppm / max(0.5 * detune_spread, 1.0e-6)
    lock_margin_abs = adler_half_ppm / max(max_abs_det, 1.0e-6)

    return StackThermalResult(
        tiers=design.tiers,
        converged=True,
        runaway=False,
        tier_mean_dt_k=tuple(tier_mean_dt),
        tier_peak_dt_k=tuple(tier_peak_dt),
        tier_detune_ppm=tuple(tier_detune),
        max_dt_k=max_dt,
        vertical_grad_dt_k=vert_grad,
        lateral_spread_dt_k=lat_spread,
        max_abs_detune_ppm=max_abs_det,
        tier_detune_spread_ppm=detune_spread,
        adler_lock_half_ppm=adler_half_ppm,
        lock_margin_rel=lock_margin_rel,
        lock_margin_abs=lock_margin_abs,
        total_power_w=total_clk_w + total_leak_w,
        leakage_power_w=total_leak_w,
        clock_loss_w=total_clk_w,
        q_eff_min=q_eff_min,
        iterations=iters,
        residual_k=residual,
        tsv_overhead_pct=design.tsv_area_frac * 100.0,
        r_bond_k_mm2_per_w=r_bond_k_mm2,
    )
