from __future__ import annotations

import math
from dataclasses import asdict, dataclass

import numpy as np
from skfem import Basis, BilinearForm, ElementHex1, MeshHex, enforce, solve

from .coil_catalog import copper_sigma_s_per_m
from .fasthenry import DEFAULT_FASTHENRY_BIN, run_fasthenry

EPS0 = 8.8541878128e-12
ASAP7_M4_C_2P5D_AF_PER_UM = 178.475
ASAP7_M5_C_2P5D_AF_PER_UM = 164.264


@dataclass(frozen=True)
class HtreeCaseResult:
    label: str
    pitch_nm: float
    shielded: bool
    c_self_af_per_um: float
    c_mutual_af_per_um: float
    c_miller_antiphase_af_per_um: float
    c_crossover_3d_fringe_af: float
    c_2p5d_rule_af_per_um: float
    fringe_excess_pct: float
    miller_excess_vs_2p5d_pct: float
    coupling_ratio_pct: float
    l_loop_same_return_nh_per_mm: float
    l_loop_far_return_nh_per_mm: float
    r_ac_ohm_per_mm: float

    def to_dict(self) -> dict[str, object]:
        return asdict(self)


def _mesh_1d(stops: list[float], max_h: float) -> np.ndarray:
    uniq = sorted({round(v, 11) for v in stops})
    pts = [uniq[0]]
    for a, b in zip(uniq[:-1], uniq[1:]):
        if b - a <= 1.0e-12:
            continue
        n = max(1, int(math.ceil((b - a) / max_h)))
        pts.extend(np.linspace(a, b, n + 1)[1:].tolist())
    return np.asarray(pts, dtype=np.float64)


def _solve_htree_3d_fem(
    wire_w_nm: float,
    phase_pitch_nm: float,
    metal_t_nm: float,
    via_h_nm: float,
    shielded: bool,
    eps_ild: float = 2.75,
) -> tuple[float, float, float]:
    nm = 1.0e-9
    w = wire_w_nm * nm
    step = phase_pitch_nm * nm
    t = metal_t_nm * nm
    hv = via_h_nm * nm
    h_m3 = 36.0 * nm
    x_span = max(3.5 * step, 240.0 * nm)
    y_len = 240.0 * nm

    x_stops = [
        -x_span,
        -0.5 * step - 0.5 * w,
        -0.5 * step + 0.5 * w,
        0.5 * step - 0.5 * w,
        0.5 * step + 0.5 * w,
        x_span,
    ]
    if shielded:
        x_stops.extend(
            [
                -0.5 * w,
                0.5 * w,
                -step - 0.5 * w,
                -step + 0.5 * w,
                step - 0.5 * w,
                step + 0.5 * w,
            ]
        )
    y_stops = [0.0, 0.5 * y_len - 0.5 * w, 0.5 * y_len + 0.5 * w, y_len]
    z_m4_0 = h_m3
    z_m4_1 = h_m3 + t
    z_m5_0 = z_m4_1 + hv
    z_m5_1 = z_m5_0 + t
    z_top = z_m5_1 + 3.0 * t
    z_stops = [0.0, z_m4_0, z_m4_1, z_m5_0, z_m5_1, z_top]

    xs = _mesh_1d(x_stops, max_h=24.0 * nm)
    ys = _mesh_1d(y_stops, max_h=30.0 * nm)
    zs = _mesh_1d(z_stops, max_h=24.0 * nm)
    mesh = MeshHex.init_tensor(xs, ys, zs)
    basis = Basis(mesh, ElementHex1(), intorder=2)

    @BilinearForm
    def laplace_3d(u, v, _):
        return (EPS0 * eps_ild) * (
            u.grad[0] * v.grad[0] + u.grad[1] * v.grad[1] + u.grad[2] * v.grad[2]
        )

    A = laplace_3d.assemble(basis)

    def m4_wire(xc: float) -> np.ndarray:
        tol = 1.0e-11
        return mesh.nodes_satisfying(
            lambda x: (
                (x[0] >= xc - 0.5 * w - tol)
                & (x[0] <= xc + 0.5 * w + tol)
                & (x[2] >= z_m4_0 - tol)
                & (x[2] <= z_m4_1 + tol)
            )
        )

    tol = 1.0e-11
    m5_cross = mesh.nodes_satisfying(
        lambda x: (
            (x[1] >= 0.5 * y_len - 0.5 * w - tol)
            & (x[1] <= 0.5 * y_len + 0.5 * w + tol)
            & (x[2] >= z_m5_0 - tol)
            & (x[2] <= z_m5_1 + tol)
        )
    )
    gnd_bot = mesh.nodes_satisfying(lambda x: x[2] <= tol)
    ph1 = m4_wire(-0.5 * step)
    ph2 = m4_wire(0.5 * step)
    shields = [m4_wire(0.0), m4_wire(-step), m4_wire(step)] if shielded else []
    gnd_all = np.unique(np.concatenate([gnd_bot, m5_cross] + shields))
    d_all = np.unique(np.concatenate([gnd_all, ph1, ph2]))
    rhs = np.zeros(mesh.nvertices, dtype=np.float64)

    x1 = np.zeros(mesh.nvertices, dtype=np.float64)
    x1[ph1] = 1.0
    v1 = solve(*enforce(A, rhs, x=x1, D=d_all))
    c11 = float(v1 @ (A @ v1))

    x2 = np.zeros(mesh.nvertices, dtype=np.float64)
    x2[ph2] = 1.0
    v2 = solve(*enforce(A, rhs, x=x2, D=d_all))
    c12 = max(0.0, -float(v1 @ (A @ v2)))

    d_nocross = np.unique(np.concatenate([gnd_bot, ph1, ph2] + shields))
    v1_nc = solve(*enforce(A, rhs, x=x1, D=d_nocross))
    c11_nc = float(v1_nc @ (A @ v1_nc))
    c_cross_3d = max(0.0, c11 - c11_nc)

    len_um = y_len * 1.0e6
    return (c11 / len_um) * 1.0e18, (c12 / len_um) * 1.0e18, c_cross_3d * 1.0e18


def _solve_htree_trunk_peec(
    wire_w_um: float,
    wire_t_um: float,
    return_dist_um: float,
    dual_coplanar: bool,
    freq_hz: float = 1.0e9,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> tuple[float, float]:
    length_um = 200.0
    sigma_per_um = copper_sigma_s_per_m(25.0) * 1.0e-6
    lines = [
        "* ASAP7 H-tree M4 trunk loop",
        ".units um",
        f".default sigma={sigma_per_um:.6g} rw=2.0 rh=2.0",
        "Ns0 x=0 y=0 z=0",
        f"Ns1 x={length_um:.4f} y=0 z=0",
        f"Nr0 x=0 y={return_dist_um:.4f} z=0",
        f"Nr1 x={length_um:.4f} y={return_dist_um:.4f} z=0",
        f"Es Ns0 Ns1 w={wire_w_um:.5f} h={wire_t_um:.5f} nwinc=3 nhinc=3",
        f"Er Nr1 Nr0 w={wire_w_um:.5f} h={wire_t_um:.5f} nwinc=3 nhinc=3",
        f"Ec Ns1 Nr1 w={wire_w_um:.5f} h={wire_t_um:.5f} nwinc=1 nhinc=1",
    ]
    if dual_coplanar:
        lines.extend(
            [
                f"Ng0 x=0 y={-return_dist_um:.4f} z=0",
                f"Ng1 x={length_um:.4f} y={-return_dist_um:.4f} z=0",
                f"Eg Ng0 Ng1 w={wire_w_um:.5f} h={wire_t_um:.5f} nwinc=3 nhinc=3",
                ".equiv Nr0 Ng0",
                ".equiv Nr1 Ng1",
            ]
        )
    lines.extend(
        [
            ".external Ns0 Nr0 loop",
            f".freq fmin={freq_hz:.6g} fmax={freq_hz:.6g} ndec=1",
            ".end",
        ]
    )
    freqs, mats = run_fasthenry("\n".join(lines) + "\n", fasthenry_bin=fasthenry_bin)
    z = mats[0][0][0]
    scale_per_mm = 1000.0 / length_um
    return (
        z.imag / (2.0 * math.pi * freqs[0])
    ) * 1.0e9 * scale_per_mm, z.real * scale_per_mm


def analyze_htree_shielding(
    wire_w_nm: float = 24.0,
    wire_sp_nm: float = 24.0,
    metal_t_nm: float = 48.0,
    via_h_nm: float = 48.0,
    freq_hz: float = 1.0e9,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, object]:
    min_pitch = wire_w_nm + wire_sp_nm
    wide_pitch = 2.0 * min_pitch
    l_same_1ret, r_same_1ret = _solve_htree_trunk_peec(
        wire_w_nm * 1.0e-3,
        metal_t_nm * 1.0e-3,
        min_pitch * 1.0e-3,
        False,
        freq_hz,
        fasthenry_bin,
    )
    l_same_2ret, r_same_2ret = _solve_htree_trunk_peec(
        wire_w_nm * 1.0e-3,
        metal_t_nm * 1.0e-3,
        min_pitch * 1.0e-3,
        True,
        freq_hz,
        fasthenry_bin,
    )
    l_far_ret, r_far_ret = _solve_htree_trunk_peec(
        wire_w_nm * 1.0e-3,
        metal_t_nm * 1.0e-3,
        8.0 * min_pitch * 1.0e-3,
        False,
        freq_hz,
        fasthenry_bin,
    )

    specs = [
        (
            "unshielded_min_pitch_48nm",
            min_pitch,
            False,
            l_same_1ret,
            l_far_ret,
            r_far_ret,
        ),
        (
            "unshielded_fixed_pitch_96nm",
            wide_pitch,
            False,
            l_same_1ret,
            l_far_ret,
            r_same_1ret,
        ),
        (
            "coplanar_shielded_96nm",
            wide_pitch,
            True,
            l_same_2ret,
            l_same_2ret,
            r_same_2ret,
        ),
    ]
    cases: dict[str, HtreeCaseResult] = {}
    for label, pitch_nm, shielded, l_same, l_far, r_ac in specs:
        c_self, c_mut, c_cross = _solve_htree_3d_fem(
            wire_w_nm, pitch_nm, metal_t_nm, via_h_nm, shielded=shielded
        )
        c_miller = c_self + c_mut
        cases[label] = HtreeCaseResult(
            label=label,
            pitch_nm=pitch_nm,
            shielded=shielded,
            c_self_af_per_um=round(c_self, 3),
            c_mutual_af_per_um=round(c_mut, 3),
            c_miller_antiphase_af_per_um=round(c_miller, 3),
            c_crossover_3d_fringe_af=round(c_cross, 4),
            c_2p5d_rule_af_per_um=ASAP7_M4_C_2P5D_AF_PER_UM,
            fringe_excess_pct=round(
                (c_self - ASAP7_M4_C_2P5D_AF_PER_UM)
                / ASAP7_M4_C_2P5D_AF_PER_UM
                * 100.0,
                2,
            ),
            miller_excess_vs_2p5d_pct=round(
                (c_miller - ASAP7_M4_C_2P5D_AF_PER_UM)
                / ASAP7_M4_C_2P5D_AF_PER_UM
                * 100.0,
                2,
            ),
            coupling_ratio_pct=round((c_mut / max(c_self, 1.0e-9)) * 100.0, 2),
            l_loop_same_return_nh_per_mm=round(l_same, 4),
            l_loop_far_return_nh_per_mm=round(l_far, 4),
            r_ac_ohm_per_mm=round(r_ac, 2),
        )

    un_min = cases["unshielded_min_pitch_48nm"]
    un_fix = cases["unshielded_fixed_pitch_96nm"]
    sh = cases["coplanar_shielded_96nm"]
    return {
        "asap7_m4_2p5d_rule_af_per_um": ASAP7_M4_C_2P5D_AF_PER_UM,
        "asap7_m5_2p5d_rule_af_per_um": ASAP7_M5_C_2P5D_AF_PER_UM,
        "cases": {k: v.to_dict() for k, v in cases.items()},
        "crosstalk_reduction_fixed_pitch_x": round(
            un_fix.c_mutual_af_per_um / max(sh.c_mutual_af_per_um, 1.0e-9), 2
        ),
        "crosstalk_reduction_vs_min_pitch_x": round(
            un_min.c_mutual_af_per_um / max(sh.c_mutual_af_per_um, 1.0e-9), 2
        ),
        "loop_inductance_reduction_same_return_pct": round(
            (1.0 - l_same_2ret / max(l_same_1ret, 1.0e-9)) * 100.0, 2
        ),
        "loop_inductance_reduction_vs_far_return_pct": round(
            (1.0 - l_same_2ret / max(l_far_ret, 1.0e-9)) * 100.0, 2
        ),
    }
