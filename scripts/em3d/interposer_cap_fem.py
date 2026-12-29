from __future__ import annotations

import math
from typing import TYPE_CHECKING

import numpy as np
from scipy.sparse.linalg import splu
from skfem import Basis, BilinearForm, ElementQuad1, MeshQuad

if TYPE_CHECKING:
    from .interposer_em import InterposerCoilDesign

EPS0 = 8.8541878128e-12
EPS_GLASS = 5.1
EPS_SIO2 = 3.9
EPS_PASS = 2.7
OCTAGON_RADIUS_SCALE = (8.0 * math.sin(math.pi / 8.0)) / math.pi


def _coords_1d(stops: list[float], max_h: float) -> np.ndarray:
    uniq = sorted({round(v, 11) for v in stops})
    pts = [uniq[0]]
    for a, b in zip(uniq[:-1], uniq[1:]):
        if b - a <= 1.0e-11:
            continue
        n = max(1, int(math.ceil((b - a) / max_h)))
        pts.extend(np.linspace(a, b, n + 1)[1:].tolist())
    return np.asarray(pts, dtype=np.float64)


def _coords_1d_z_sub(
    stops: list[float], h_sub: float, h_sub_step: float, max_h: float
) -> np.ndarray:
    uniq = sorted({round(v, 11) for v in stops})
    pts = [uniq[0]]
    for a, b in zip(uniq[:-1], uniq[1:]):
        if b - a <= 1.0e-11:
            continue
        step = h_sub_step if (0.5 * (a + b) <= h_sub) else max_h
        n = max(1, int(math.ceil((b - a) / step)))
        pts.extend(np.linspace(a, b, n + 1)[1:].tolist())
    return np.asarray(pts, dtype=np.float64)


def extract_spiral_caps_axisym_fem(
    design: InterposerCoilDesign, mesh_scale: float = 1.25
) -> tuple[float, float]:
    w = design.trace_w_um * 1.0e-6
    s = design.space_um * 1.0e-6
    t = design.cu_thick_um * 1.0e-6
    pitch = w + s
    h_sub = (
        design.si_oxide_um if design.substrate == "silicon" else design.glass_thick_um
    ) * 1.0e-6
    eps_sub = EPS_SIO2 if design.substrate == "silicon" else EPS_GLASS
    h_pass = max(t * 1.4, 15.0e-6)
    h_air = max(0.8 * design.outer_diam_um * 1.0e-6, 400.0e-6)

    r_out_c = (0.5 * design.outer_diam_um - 0.5 * design.trace_w_um) * 1.0e-6
    n_full = int(math.floor(design.turns))
    frac = design.turns - n_full
    n_rings = n_full + (1 if frac > 1.0e-6 else 0)
    ring_weights = [1.0] * n_full + ([frac] if frac > 1.0e-6 else [])
    ring_bounds: list[tuple[float, float]] = []
    for k in range(n_rings):
        rk = (r_out_c - k * pitch) * OCTAGON_RADIUS_SCALE
        ring_bounds.append((max(1.0e-6, rk - 0.5 * w), rk + 0.5 * w))

    r_scale = ring_bounds[0][1]
    r_far = max(2.2 * r_scale, r_scale + 2.5 * h_sub)
    r_stops = [0.0, r_far] + [val for pair in ring_bounds for val in pair]
    z_stops = [0.0, h_sub, h_sub + t, h_sub + h_pass, h_sub + h_air]

    rs = _coords_1d(r_stops, max_h=max(w * 0.45, s * 0.65) / mesh_scale)
    h_sub_step = min(max(t * 0.55, h_sub / 12.0), h_sub / 2.5) / mesh_scale
    zs = _coords_1d_z_sub(
        z_stops, h_sub, h_sub_step, max_h=max(t * 0.6, h_sub / 10.0) / mesh_scale
    )
    mesh = MeshQuad.init_tensor(rs, zs)
    basis = Basis(mesh, ElementQuad1(), intorder=2)
    zq = np.asarray(basis.global_coordinates())[1]
    eps_r = np.where(zq < h_sub, eps_sub, np.where(zq < h_sub + h_pass, EPS_PASS, 1.0))

    @BilinearForm
    def lap_axi(u, v, w_f):
        r_hat = np.maximum(w_f.x[0], 1.0e-12) / r_scale
        return (w_f.eps_r * r_hat) * (u.grad[0] * v.grad[0] + u.grad[1] * v.grad[1])

    A = lap_axi.assemble(basis, eps_r=eps_r)
    c_scale = 2.0 * math.pi * EPS0 * r_scale
    tol = 1.0e-9
    gnd = mesh.nodes_satisfying(lambda x: x[1] <= tol)
    rnodes = [
        mesh.nodes_satisfying(
            lambda x, a=r0, b=r1: (
                (x[0] >= a - tol)
                & (x[0] <= b + tol)
                & (x[1] >= h_sub - tol)
                & (x[1] <= h_sub + t + tol)
            )
        )
        for r0, r1 in ring_bounds
    ]
    d_all = np.unique(np.concatenate([gnd] + rnodes))
    free = np.setdiff1d(np.arange(mesh.nvertices), d_all)
    lu = splu(A.tocsc()[free][:, free])
    a_fd = A[free][:, d_all]

    phis: list[np.ndarray] = []
    for k in range(n_rings):
        phi = np.zeros(mesh.nvertices, dtype=np.float64)
        phi[rnodes[k]] = 1.0
        phi[free] = lu.solve(-(a_fd @ phi[d_all]))
        phis.append(phi)

    c_mat = np.zeros((n_rings, n_rings), dtype=np.float64)
    for i in range(n_rings):
        a_phi = A @ phis[i]
        for j in range(i, n_rings):
            val = float(phis[j] @ a_phi) * c_scale
            c_mat[i, j] = val
            c_mat[j, i] = val

    c_g = np.sum(c_mat, axis=1)
    c_sub_total = float(sum(ring_weights[i] * max(0.0, c_g[i]) for i in range(n_rings)))
    c_tt_eff = 0.0
    for i in range(n_rings - 1):
        c_m = max(0.0, -c_mat[i, i + 1])
        c_tt_eff += ring_weights[i + 1] * c_m / (design.turns * design.turns)
    return max(1.0e-18, c_sub_total), max(1.0e-18, c_tt_eff)


def extract_overlap_cap_fem(
    design: InterposerCoilDesign, mesh_scale: float = 1.25
) -> float:
    w = design.trace_w_um * 1.0e-6
    t = design.cu_thick_um * 1.0e-6
    g = design.underpass_gap_um * 1.0e-6
    eps_ov = EPS_SIO2 if design.substrate == "silicon" else EPS_GLASS
    margin = max(3.0 * w, 8.0 * g)

    xs = _coords_1d(
        [-margin, -0.5 * w, 0.5 * w, margin], max_h=min(w * 0.25, g * 0.55) / mesh_scale
    )
    zs = _coords_1d(
        [-margin, -t - g, -g, 0.0, t, margin],
        max_h=min(t * 0.35, g * 0.45) / mesh_scale,
    )
    mesh = MeshQuad.init_tensor(xs, zs)
    basis = Basis(mesh, ElementQuad1(), intorder=2)
    zq = np.asarray(basis.global_coordinates())[1]
    eps_r = np.where(zq < 0.0, eps_ov, EPS_PASS)

    @BilinearForm
    def lap_ov(u, v, w_f):
        return w_f.eps_r * (u.grad[0] * v.grad[0] + u.grad[1] * v.grad[1])

    A = lap_ov.assemble(basis, eps_r=eps_r)
    tol = 1.0e-9
    top = mesh.nodes_satisfying(
        lambda x: (
            (x[0] >= -0.5 * w - tol)
            & (x[0] <= 0.5 * w + tol)
            & (x[1] >= -tol)
            & (x[1] <= t + tol)
        )
    )
    bot = mesh.nodes_satisfying(lambda x: (x[1] >= -g - t - tol) & (x[1] <= -g + tol))
    d_all = np.unique(np.concatenate([top, bot]))
    free = np.setdiff1d(np.arange(mesh.nvertices), d_all)
    phi = np.zeros(mesh.nvertices, dtype=np.float64)
    phi[top] = 1.0
    phi[free] = splu(A.tocsc()[free][:, free]).solve(-(A[free][:, d_all] @ phi[d_all]))
    c_per_m = float(phi @ (A @ phi)) * EPS0
    n_cross = max(1.0, design.turns)
    return max(1.0e-18, n_cross * c_per_m * w)
