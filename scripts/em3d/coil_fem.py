from __future__ import annotations

import math
from dataclasses import asdict, dataclass

import numpy as np
from scipy.special import jv
from skfem import (
    Basis,
    BilinearForm,
    ElementQuad1,
    LinearForm,
    MeshQuad,
    enforce,
    solve,
)

from .coil_cap_fem import solve_rm_winding_cap_fem
from .coil_catalog import CORES, MATERIALS, CoreSpec, copper_sigma_s_per_m

MU0 = 4.0e-7 * math.pi
EPS0 = 8.8541878128e-12
TAN_DELTA_WINDING_INS = 0.008
COIL_T_RUNAWAY_C = 180.0
COIL_CONVERGE_TOL_C = 0.05


@dataclass(frozen=True)
class CoilDesign:
    core_name: str
    material_name: str
    turns: int
    air_gap_mm: float
    strand_diam_mm: float
    strands: int
    standoff_mm: float
    freq_hz: float = 1.0e6
    v_ac_rms_v: float = 0.67175
    ambient_c: float = 25.0
    air_radius_mm: float = 7.5
    air_length_mm: float = 12.0
    bobbin_sections: int = 1
    worst_case_core_loss: bool = False
    tan_delta_ins: float = TAN_DELTA_WINDING_INS


@dataclass(frozen=True)
class CoilResult:
    l_uh: float
    r_dc_ohm: float
    r_ac_cu_ohm: float
    r_core_ohm: float
    r_diel_ohm: float
    r_total_ohm: float
    q_cu: float
    q_core: float
    q_eff: float
    c_par_pf: float
    srf_mhz: float
    i_rms_ma: float
    b_peak_mt: float
    p_loss_mw: float
    temp_c: float
    thermal_converged: bool
    thermal_runaway: bool
    fill_factor: float
    fringing_factor: float
    footprint_mm2: float
    mu_eff: float
    n_layers_int: int
    radial_build_mm: float
    radial_margin_mm: float
    fits_window: bool

    def to_dict(self) -> dict[str, object]:
        return asdict(self)


def _mesh_coords_1d(stops: list[float], max_h: float) -> np.ndarray:
    uniq = sorted({round(v, 10) for v in stops})
    pts = [uniq[0]]
    for a, b in zip(uniq[:-1], uniq[1:]):
        span = b - a
        if span <= 1.0e-9:
            continue
        n = max(1, int(math.ceil(span / max_h)))
        pts.extend(np.linspace(a, b, n + 1)[1:].tolist())
    return np.asarray(pts, dtype=np.float64)


def _skin_and_prox_factors(
    strand_d_m: float, freq_hz: float, sigma_s_m: float
) -> tuple[float, float]:
    delta = math.sqrt(2.0 / (2.0 * math.pi * freq_hz * MU0 * sigma_s_m))
    a = 0.5 * strand_d_m
    x = a / delta
    if x < 1.0e-3:
        return 1.0 + (x**4) / 48.0, (x**4) / 4.0
    alpha = complex(1.0, -1.0) * x
    j0 = jv(0, alpha)
    j1 = jv(1, alpha)
    fr = float((0.5 * alpha * j0 / j1).real)
    gr = float(-(alpha * j1 / j0).real)
    return max(1.0, fr), max(0.0, gr)


def check_rm_window_fit(
    design: CoilDesign, core: CoreSpec
) -> tuple[bool, int, float, float, float, float, float]:
    bundle_d = design.strand_diam_mm * 1.0e-3 * math.sqrt(design.strands / 0.58) * 1.15
    sec = max(1, design.bobbin_sections)
    section_h = (core.usable_bobbin_h_mm(sec) / float(sec)) * 1.0e-3
    turns_per_layer_sec = int(math.floor(section_h / max(bundle_d, 1.0e-6)))
    if (
        turns_per_layer_sec < 1
        or design.air_gap_mm < 0.0
        or design.air_gap_mm > core.max_gap_mm + 1.0e-9
    ):
        return False, 0, bundle_d, 0.0, -1.0, 0.0, 0.0
    turns_per_sec_max = int(math.ceil(design.turns / float(sec)))
    n_layers_int = int(math.ceil(turns_per_sec_max / float(turns_per_layer_sec)))
    radial_build = bundle_d + max(0, n_layers_int - 1) * 0.866 * bundle_d
    r_in = (core.bobbin_r_in_mm + design.standoff_mm) * 1.0e-3
    r_lim = core.bobbin_r_out_mm * 1.0e-3
    radial_margin = r_lim - (r_in + radial_build)
    fits = radial_margin >= -1.0e-9
    axial_used_sec = min(
        section_h, min(turns_per_sec_max, turns_per_layer_sec) * bundle_d
    )
    axial_used = sec * axial_used_sec
    cu_area = (
        design.turns
        * design.strands
        * 0.25
        * math.pi
        * ((design.strand_diam_mm * 1.0e-3) ** 2)
    )
    bobbin_area = (
        (core.bobbin_r_out_mm - core.bobbin_r_in_mm)
        * core.usable_bobbin_h_mm(sec)
        * 1.0e-6
    )
    fill = cu_area / max(bobbin_area, 1.0e-12)
    return fits, n_layers_int, bundle_d, radial_build, radial_margin, axial_used, fill


def _solve_axisym_fem(
    xs: np.ndarray,
    zs: np.ndarray,
    mu_r_fn,
    j_phi_fn,
    win_mask_fn,
    core_mask_fn,
) -> tuple[float, float, np.ndarray, np.ndarray]:
    mesh = MeshQuad.init_tensor(xs, zs)
    basis = Basis(mesh, ElementQuad1(), intorder=2)
    coords = np.asarray(basis.global_coordinates())
    r_q = np.maximum(coords[0], 1.0e-9)
    z_q = coords[1]
    mu_r = mu_r_fn(r_q, z_q)
    j_phi = j_phi_fn(r_q, z_q)

    @BilinearForm
    def a_form(u, v, w):
        r = np.maximum(w.x[0], 1.0e-9)
        nu = 1.0 / (MU0 * w.mu_r * r)
        return nu * (u.grad[0] * v.grad[0] + u.grad[1] * v.grad[1])

    @LinearForm
    def l_form(v, w):
        return w.j_phi * v

    A = a_form.assemble(basis, mu_r=mu_r)
    b = l_form.assemble(basis, j_phi=j_phi)

    r_max = float(xs[-1])
    z_max = float(zs[-1])
    dirichlet = mesh.nodes_satisfying(
        lambda x: (
            (x[0] <= 1.0e-12) | (x[0] >= r_max - 1.0e-12) | (x[1] >= z_max - 1.0e-12)
        )
    )
    psi = solve(*enforce(A, b, D=dirichlet))

    dpsi = basis.interpolate(psi).grad
    br = -dpsi[1] / r_q
    bz = dpsi[0] / r_q
    b_mag = np.hypot(br, bz)
    h_mag = b_mag / (MU0 * mu_r)
    dx = basis.dx
    wm = 2.0 * math.pi * float(np.sum((b_mag * b_mag / (MU0 * mu_r)) * r_q * dx))
    l_h = 2.0 * wm

    w_mask = win_mask_fn(r_q, z_q)
    c_mask = core_mask_fn(r_q, z_q)
    int_h2_vol = 4.0 * math.pi * float(np.sum((h_mag * h_mag) * r_q * w_mask * dx))
    core_b = b_mag * c_mask
    core_vol_w = 4.0 * math.pi * r_q * c_mask * dx
    return l_h, int_h2_vol, core_b, core_vol_w


def solve_rm_coil(
    design: CoilDesign,
    mesh_div: int = 44,
    allow_overflow: bool = False,
    cap_mesh_scale: float = 1.25,
) -> CoilResult:
    core = CORES[design.core_name]
    mat = MATERIALS[design.material_name]
    fits, n_layers_int, bundle_d, radial_build, radial_margin, axial_used, fill = (
        check_rm_window_fit(design, core)
    )
    if not fits and not allow_overflow:
        raise ValueError(
            f"winding overflows {design.core_name} bobbin window (margin={radial_margin * 1e3:.3f} mm, gap={design.air_gap_mm:.2f} mm)"
        )

    r_post = core.r_post_mm * 1.0e-3
    r_win_out = core.r_win_out_mm * 1.0e-3
    r_outer = core.r_outer_mm * 1.0e-3
    h_win_half = 0.5 * core.h_win_mm * 1.0e-3
    h_tot_half = 0.5 * core.h_total_mm * 1.0e-3
    lg_eff = (max(0.0, design.air_gap_mm) + core.mating_gap_mm) * 1.0e-3
    lg_half = 0.5 * lg_eff

    r_in = (core.bobbin_r_in_mm + design.standoff_mm) * 1.0e-3
    r_w_out = min(core.bobbin_r_out_mm * 1.0e-3, r_in + max(radial_build, 0.2e-3))
    z_w_half = 0.5 * max(axial_used, bundle_d)
    r_far = r_outer * 1.9
    z_far = core.h_total_mm * 0.95e-3
    r_stops = [0.0, r_post, r_in, r_w_out, r_win_out, r_outer, r_far]
    z_stops = [0.0, lg_half, z_w_half, h_win_half, h_tot_half, z_far]
    xs = _mesh_coords_1d(r_stops, max_h=r_outer / float(mesh_div))
    zs = _mesh_coords_1d(z_stops, max_h=(core.h_total_mm * 1.0e-3) / float(mesh_div))

    a_wind_full = (r_w_out - r_in) * (2.0 * z_w_half)
    j_val = float(design.turns) / max(a_wind_full, 1.0e-12)

    def core_mask_fn(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        in_post = (r <= r_post) & (z >= lg_half) & (z <= h_tot_half)
        in_yoke = (r <= r_outer) & (z >= h_win_half) & (z <= h_tot_half)
        in_outer = (r >= r_win_out) & (r <= r_outer) & (z <= h_tot_half)
        return (in_post | in_yoke | in_outer).astype(np.float64)

    def outer_region_fn(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        in_post = (r <= r_post) & (z >= lg_half) & (z <= h_tot_half)
        in_yoke = (r > r_post) & (r <= r_outer) & (z >= h_win_half) & (z <= h_tot_half)
        in_outer = (r >= r_win_out) & (r <= r_outer) & (z <= h_tot_half)
        return ((in_yoke | in_outer) & (~in_post)).astype(np.float64)

    def win_mask_fn(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        return ((r >= r_in) & (r <= r_w_out) & (z <= z_w_half)).astype(np.float64)

    def j_phi_fn(r: np.ndarray, z: np.ndarray) -> np.ndarray:
        return j_val * win_mask_fn(r, z)

    c_par_pf = solve_rm_winding_cap_fem(
        core=core,
        turns=design.turns,
        bobbin_sections=design.bobbin_sections,
        bundle_d_m=bundle_d,
        standoff_m=design.standoff_mm * 1.0e-3,
        mesh_scale=cap_mesh_scale,
    )
    c_par_f = c_par_pf * 1.0e-12

    temp_c = design.ambient_c
    result: CoilResult | None = None
    for it in range(1, 21):
        mu_i_t = mat.mu_at_temp(temp_c)

        def mu_r_fn(r: np.ndarray, z: np.ndarray) -> np.ndarray:
            c_all = core_mask_fn(r, z)
            c_out = outer_region_fn(r, z)
            c_in = np.maximum(0.0, c_all - c_out)
            mu_out = 1.0 + core.outer_leg_fill * (mu_i_t - 1.0)
            return 1.0 + (mu_i_t - 1.0) * c_in + (mu_out - 1.0) * c_out

        l_h, int_h2_vol, core_b_per_a, core_vol_w = _solve_axisym_fem(
            xs, zs, mu_r_fn, j_phi_fn, win_mask_fn, core_mask_fn
        )
        mean_r = 0.5 * (r_in + r_w_out)
        l_wire = 2.0 * math.pi * mean_r * design.turns
        sigma = copper_sigma_s_per_m(temp_c)
        rho = 1.0 / sigma
        d_s = design.strand_diam_mm * 1.0e-3
        cu_strand_a = 0.25 * math.pi * d_s * d_s
        r_dc = rho * l_wire / (design.strands * cu_strand_a)
        fr, gr = _skin_and_prox_factors(d_s, design.freq_hz, sigma)
        strand_density = (design.turns * design.strands) / a_wind_full
        r_prox_ext = (4.0 * math.pi * rho * gr) * strand_density * int_h2_vol
        r_bundle = 0.5 * bundle_d
        h2_int_avg = (1.0 / (8.0 * math.pi * math.pi * r_bundle * r_bundle)) * max(
            0.0, 1.0 - 1.0 / design.strands
        )
        r_prox_int = (4.0 * math.pi * rho * gr) * (design.strands * l_wire) * h2_int_avg
        r_ac_cu = r_dc * fr + r_prox_ext + r_prox_int

        omega = 2.0 * math.pi * design.freq_hz
        i_rms = design.v_ac_rms_v / max(omega * l_h, 1.0e-6)
        b_peak_field = core_b_per_a * (i_rms * math.sqrt(2.0))
        b_peak_max = float(np.max(b_peak_field)) if b_peak_field.size else 0.0

        ae_m2 = core.ae_mm2 * 1.0e-6
        le_m = core.le_mm * 1.0e-3
        l_1d = MU0 * (design.turns**2) * ae_m2 / (le_m / mu_i_t + lg_eff)
        fringing = l_h / max(l_1d, 1.0e-18)
        mu_eff = l_h * le_m / (MU0 * (design.turns**2) * ae_m2)

        tan_d_lin = (
            mu_eff
            * mat.tan_delta_over_mui(
                design.freq_hz, worst_case=design.worst_case_core_loss
            )
            * mat.temp_loss_factor(temp_c)
        )
        r_core_lin = omega * l_h * tan_d_lin

        p_stein = 0.0
        if mat.cm_steinmetz > 0.0 and b_peak_max > 1.0e-6:
            pv = (
                mat.cm_steinmetz
                * (design.freq_hz**mat.alpha_f)
                * (b_peak_field**mat.beta_b)
                * mat.temp_loss_factor(temp_c)
            )
            p_eddy_core = (omega * omega * (b_peak_field**2) * ae_m2) / (
                16.0 * math.pi * mat.rho_ohm_m
            )
            p_stein = float(np.sum((pv + p_eddy_core) * core_vol_w))
        r_core_nl = p_stein / max(i_rms * i_rms, 1.0e-18)
        r_core = max(r_core_lin, r_core_nl)

        r_diel = ((omega * l_h) ** 2) * (
            omega * c_par_f * max(0.0, design.tan_delta_ins)
        )
        r_tot = r_ac_cu + r_core + r_diel

        damp = max(0.05, 1.0 - (r_tot * r_tot * c_par_f) / max(l_h, 1.0e-18))
        srf_hz = math.sqrt(damp) / (2.0 * math.pi * math.sqrt(l_h * c_par_f))
        f_ratio2 = (design.freq_hz / srf_hz) ** 2
        q_cu = (omega * l_h) / max(r_ac_cu, 1.0e-12)
        q_core = (omega * l_h) / max(r_core, 1.0e-12) if r_core > 0.0 else 1.0e9
        q_raw = (omega * l_h) / max(r_tot, 1.0e-12)
        q_eff = max(0.0, q_raw * (1.0 - f_ratio2))

        p_loss_w = (i_rms * i_rms) * r_tot
        new_temp = design.ambient_c + core.r_th_core_k_per_w * p_loss_w
        runaway = (not math.isfinite(new_temp)) or (new_temp >= COIL_T_RUNAWAY_C)
        converged = (not runaway) and (abs(new_temp - temp_c) < COIL_CONVERGE_TOL_C)

        result = CoilResult(
            l_uh=l_h * 1.0e6,
            r_dc_ohm=r_dc,
            r_ac_cu_ohm=r_ac_cu,
            r_core_ohm=r_core,
            r_diel_ohm=r_diel,
            r_total_ohm=r_tot,
            q_cu=q_cu,
            q_core=q_core,
            q_eff=q_eff,
            c_par_pf=c_par_pf,
            srf_mhz=srf_hz * 1.0e-6,
            i_rms_ma=i_rms * 1.0e3,
            b_peak_mt=b_peak_max * 1.0e3,
            p_loss_mw=p_loss_w * 1.0e3,
            temp_c=new_temp,
            thermal_converged=converged,
            thermal_runaway=runaway,
            fill_factor=fill,
            fringing_factor=fringing,
            footprint_mm2=core.footprint_mm2,
            mu_eff=mu_eff,
            n_layers_int=n_layers_int,
            radial_build_mm=radial_build * 1.0e3,
            radial_margin_mm=radial_margin * 1.0e3,
            fits_window=fits,
        )
        if runaway or converged:
            break
        temp_c = (
            0.65 * new_temp + 0.35 * temp_c
            if it >= 3 and abs(new_temp - temp_c) > 1.0
            else new_temp
        )

    assert result is not None
    return result
