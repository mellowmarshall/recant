from __future__ import annotations

import math

import numpy as np
from scipy.sparse.linalg import splu
from skfem import Basis, BilinearForm, ElementQuad1, MeshQuad

from .coil_catalog import CoreSpec

EPS0 = 8.8541878128e-12
EPS_BOBBIN = 3.0
EPS_WINDING_ENV = 1.8
ROUND_WIRE_EQ_RATIO = 0.62


def _refine_axis(
    stops: list[float],
    h_small: float,
    h_big: float,
    lo_win: float,
    hi_win: float,
    gap_thresh: float,
) -> np.ndarray:
    uniq = sorted({round(v, 10) for v in stops})
    pts = [uniq[0]]
    for a, b in zip(uniq[:-1], uniq[1:]):
        span = b - a
        if span <= 1.0e-9:
            continue
        mid = 0.5 * (a + b)
        in_w = lo_win <= mid <= hi_win
        mh = h_small if in_w else h_big
        min_n = 2 if (in_w and span < gap_thresh) else 1
        n = max(min_n, int(math.ceil(span / max(mh, 1.0e-7))))
        pts.extend(np.linspace(a, b, n + 1)[1:].tolist())
    return np.asarray(pts, dtype=np.float64)


def _solve_turn_boxes_cap_pf(
    rs: np.ndarray,
    zs: np.ndarray,
    eps_r_fn,
    r_scale: float,
    turns_boxes: list[tuple[float, float, float, float, float]],
    boundary_nodes_fn,
    boundary_potential: float = 0.5,
) -> float:
    mesh = MeshQuad.init_tensor(rs, zs)
    basis = Basis(mesh, ElementQuad1(), intorder=2)
    coords = np.asarray(basis.global_coordinates())
    eps_r = eps_r_fn(coords[0], coords[1])

    @BilinearForm
    def lap_norm(u, v, w_f):
        r_hat = np.maximum(w_f.x[0], 1.0e-12) / r_scale
        return (w_f.eps_r * r_hat) * (u.grad[0] * v.grad[0] + u.grad[1] * v.grad[1])

    A = lap_norm.assemble(basis, eps_r=eps_r)
    c_scale = 2.0 * math.pi * EPS0 * r_scale
    tol = 1.0e-9
    b_nodes = boundary_nodes_fn(mesh, tol)
    phi = np.zeros(mesh.nvertices, dtype=np.float64)
    phi[b_nodes] = boundary_potential
    d_list = [b_nodes]
    for r0, r1, z0, z1, vt in turns_boxes:
        nds = mesh.nodes_satisfying(
            lambda x, a=r0, b=r1, c=z0, d_=z1: (
                (x[0] >= a - tol)
                & (x[0] <= b + tol)
                & (x[1] >= c - tol)
                & (x[1] <= d_ + tol)
            )
        )
        phi[nds] = vt
        d_list.append(nds)
    d_all = np.unique(np.concatenate(d_list))
    free = np.setdiff1d(np.arange(mesh.nvertices), d_all)
    if free.size > 0:
        phi[free] = splu(A.tocsc()[free][:, free]).solve(
            -(A[free][:, d_all] @ phi[d_all])
        )
    return max(0.05, float(phi @ (A @ phi)) * c_scale * 1.0e12)


def solve_rm_winding_cap_fem(
    core: CoreSpec,
    turns: int,
    bobbin_sections: int,
    bundle_d_m: float,
    standoff_m: float,
    mesh_scale: float = 1.25,
) -> float:
    sec = max(1, bobbin_sections)
    d_cond = ROUND_WIRE_EQ_RATIO * bundle_d_m
    sec_h = (core.usable_bobbin_h_mm(sec) / float(sec)) * 1.0e-3
    tpl_sec = max(1, int(math.floor(sec_h / max(bundle_d_m, 1.0e-6))))
    turns_per_sec = [turns // sec + (1 if s < (turns % sec) else 0) for s in range(sec)]

    r_post = core.r_post_mm * 1.0e-3
    r_win_out = core.r_win_out_mm * 1.0e-3
    h_win_half = 0.5 * core.h_win_mm * 1.0e-3
    bob_wall = core.bobbin_wall_mm * 1.0e-3
    flange_t = 0.80e-3 if sec > 1 else 0.0
    r_in = core.bobbin_r_in_mm * 1.0e-3 + standoff_m

    turns_boxes: list[tuple[float, float, float, float, float]] = []
    turn_idx = 0
    z_base = -h_win_half + bob_wall
    for s_i in range(sec):
        n_s = turns_per_sec[s_i]
        z_sec_lo = z_base + s_i * (sec_h + flange_t)
        for k_s in range(n_s):
            lay = k_s // tpl_sec
            pos = k_s % tpl_sec
            z_idx = pos if (lay % 2 == 0) else (tpl_sec - 1 - pos)
            r_c = r_in + 0.5 * bundle_d_m + lay * 0.866 * bundle_d_m
            z_c = z_sec_lo + (z_idx + 0.5) * bundle_d_m
            v_turn = turn_idx / max(1.0, float(turns - 1))
            turns_boxes.append(
                (
                    r_c - 0.5 * d_cond,
                    r_c + 0.5 * d_cond,
                    z_c - 0.5 * d_cond,
                    z_c + 0.5 * d_cond,
                    v_turn,
                )
            )
            turn_idx += 1

    r_stops = [r_post, core.bobbin_r_in_mm * 1.0e-3, r_win_out]
    z_stops = [-h_win_half, -h_win_half + bob_wall, h_win_half - bob_wall, h_win_half]
    flanges: list[tuple[float, float]] = []
    for s_i in range(1, sec):
        zf0 = z_base + s_i * sec_h + (s_i - 1) * flange_t
        flanges.append((zf0, zf0 + flange_t))
        z_stops.extend([zf0, zf0 + flange_t])
    for r0, r1, z0, z1, _ in turns_boxes:
        r_stops.extend([r0, r1])
        z_stops.extend([z0, z1])

    r_w_hi = max(b[1] for b in turns_boxes)
    rs = _refine_axis(
        r_stops,
        h_small=0.14 * bundle_d_m / mesh_scale,
        h_big=(r_win_out - r_post) / (18.0 * mesh_scale),
        lo_win=r_in - 0.3 * bundle_d_m,
        hi_win=r_w_hi + 0.3 * bundle_d_m,
        gap_thresh=0.5 * bundle_d_m,
    )
    zs = _refine_axis(
        z_stops,
        h_small=0.14 * bundle_d_m / mesh_scale,
        h_big=(2.0 * h_win_half) / (28.0 * mesh_scale),
        lo_win=-h_win_half + bob_wall,
        hi_win=h_win_half - bob_wall,
        gap_thresh=0.5 * bundle_d_m,
    )

    def eps_r_fn(rq: np.ndarray, zq: np.ndarray) -> np.ndarray:
        in_bob = (rq < core.bobbin_r_in_mm * 1.0e-3) | (
            np.abs(zq) > h_win_half - bob_wall
        )
        for zf0, zf1 in flanges:
            in_bob = in_bob | ((zq >= zf0) & (zq <= zf1))
        in_wind = (rq >= r_in) & (rq <= r_w_hi + 0.2 * bundle_d_m) & (~in_bob)
        return np.where(in_bob, EPS_BOBBIN, np.where(in_wind, EPS_WINDING_ENV, 1.0))

    def core_bdy(mesh: MeshQuad, tol: float) -> np.ndarray:
        return mesh.nodes_satisfying(
            lambda x: (
                (x[0] <= r_post + tol)
                | (x[0] >= r_win_out - tol)
                | (x[1] <= -h_win_half + tol)
                | (x[1] >= h_win_half - tol)
            )
        )

    return _solve_turn_boxes_cap_pf(
        rs, zs, eps_r_fn, 0.5 * (r_post + r_win_out), turns_boxes, core_bdy, 0.5
    )


def solve_air_winding_cap_fem(
    turns: int,
    r_in_m: float,
    axial_len_m: float,
    bundle_d_m: float,
    mesh_scale: float = 1.25,
) -> float:
    d_cond = ROUND_WIRE_EQ_RATIO * bundle_d_m
    tpl = max(1, int(math.floor(axial_len_m / max(bundle_d_m, 1.0e-6))))
    z_lo = -0.5 * axial_len_m
    turns_boxes: list[tuple[float, float, float, float, float]] = []
    for k in range(turns):
        lay = k // tpl
        pos = k % tpl
        z_idx = pos if (lay % 2 == 0) else (tpl - 1 - pos)
        r_c = r_in_m + 0.5 * bundle_d_m + lay * 0.866 * bundle_d_m
        z_c = z_lo + (z_idx + 0.5) * bundle_d_m
        v_turn = k / max(1.0, float(turns - 1))
        turns_boxes.append(
            (
                r_c - 0.5 * d_cond,
                r_c + 0.5 * d_cond,
                z_c - 0.5 * d_cond,
                z_c + 0.5 * d_cond,
                v_turn,
            )
        )

    r_w_hi = max(b[1] for b in turns_boxes)
    r_far = max(r_w_hi * 2.5, axial_len_m * 1.8)
    z_far = max(axial_len_m * 1.6, r_w_hi * 2.2)
    r_stops = [0.0, r_far]
    z_stops = [-z_far, z_far]
    for r0, r1, z0, z1, _ in turns_boxes:
        r_stops.extend([r0, r1])
        z_stops.extend([z0, z1])

    rs = _refine_axis(
        r_stops,
        h_small=0.16 * bundle_d_m / mesh_scale,
        h_big=r_far / (18.0 * mesh_scale),
        lo_win=r_in_m - 0.4 * bundle_d_m,
        hi_win=r_w_hi + 0.4 * bundle_d_m,
        gap_thresh=0.5 * bundle_d_m,
    )
    zs = _refine_axis(
        z_stops,
        h_small=0.16 * bundle_d_m / mesh_scale,
        h_big=(2.0 * z_far) / (26.0 * mesh_scale),
        lo_win=z_lo - 0.4 * bundle_d_m,
        hi_win=-z_lo + 0.4 * bundle_d_m,
        gap_thresh=0.5 * bundle_d_m,
    )

    def eps_r_fn(rq: np.ndarray, zq: np.ndarray) -> np.ndarray:
        in_wind = (
            (rq >= r_in_m - 0.2 * bundle_d_m)
            & (rq <= r_w_hi + 0.2 * bundle_d_m)
            & (np.abs(zq) <= 0.5 * axial_len_m)
        )
        return np.where(in_wind, EPS_WINDING_ENV, 1.0)

    def far_bdy(mesh: MeshQuad, tol: float) -> np.ndarray:
        return mesh.nodes_satisfying(
            lambda x: (
                (x[0] >= r_far - tol) | (x[1] <= -z_far + tol) | (x[1] >= z_far - tol)
            )
        )

    return _solve_turn_boxes_cap_pf(
        rs, zs, eps_r_fn, 0.5 * (r_in_m + r_w_hi), turns_boxes, far_bdy, 0.5
    )
