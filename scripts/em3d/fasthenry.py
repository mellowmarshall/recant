from __future__ import annotations

import math
import os
import re
import subprocess
import tempfile
from dataclasses import dataclass

from .coil_catalog import copper_sigma_s_per_m

DEFAULT_FASTHENRY_BIN = "/var/tmp/sim-engine2-3dem/fasthenry"
MU0 = 4.0e-7 * math.pi
RF_DEFAULT_NW = 9
RF_DEFAULT_NH = 5
RF_DEFAULT_RW = 2.6
RF_DEFAULT_RH = 2.5
RF_DEFAULT_GSEG = 10
RF_DEFAULT_GND_NH = 5
RF_DEFAULT_GND_RH = 2.0
RF_FINE_NW = 13
RF_FINE_NH = 9
RF_FINE_RW = 2.2
RF_FINE_RH = 2.0
RF_FINE_GSEG = 14
RF_FINE_GND_NH = 7
RF_FINE_GND_RH = 2.0


@dataclass(frozen=True)
class FastHenryResult:
    freqs_hz: tuple[float, ...]
    r_ohm: tuple[float, ...]
    l_h: tuple[float, ...]
    z_matrix_count: int


_FREQ_RE = re.compile(
    r"Impedance matrix for frequency\s*=\s*([0-9eE.+-]+)\s+(\d+)\s*x\s*(\d+)"
)
_COMPLEX_RE = re.compile(r"([+-]?[0-9eE.+-]+)\s+([+-][0-9eE.+-]+)j")


def _parse_zc_mat(text: str) -> tuple[list[float], list[list[list[complex]]]]:
    freqs: list[float] = []
    mats: list[list[list[complex]]] = []
    lines = text.splitlines()
    idx = 0
    while idx < len(lines):
        m = _FREQ_RE.search(lines[idx])
        if not m:
            idx += 1
            continue
        freq = float(m.group(1))
        nrows = int(m.group(2))
        ncols = int(m.group(3))
        idx += 1
        rows: list[list[complex]] = []
        while len(rows) < nrows and idx < len(lines):
            pairs = _COMPLEX_RE.findall(lines[idx])
            if pairs:
                row = [
                    complex(float(re_s), float(im_s)) for re_s, im_s in pairs[:ncols]
                ]
                rows.append(row)
            idx += 1
        freqs.append(freq)
        mats.append(rows)
    return freqs, mats


def run_fasthenry(
    inp_text: str,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
    timeout_s: float = 360.0,
) -> tuple[list[float], list[list[list[complex]]]]:
    with tempfile.TemporaryDirectory(prefix="fh3d_", dir="/tmp") as tmpdir:
        inp_path = os.path.join(tmpdir, "geom.inp")
        with open(inp_path, "w", encoding="utf-8") as fh:
            fh.write(inp_text)
        proc = subprocess.run(
            ["nice", "-n", "19", fasthenry_bin, inp_path, "-S", "_out"],
            cwd=tmpdir,
            capture_output=True,
            text=True,
            timeout=timeout_s,
            check=False,
        )
        if proc.returncode != 0:
            raise RuntimeError(
                f"fasthenry failed ({proc.returncode}): {proc.stderr[-400:]}"
            )
        mat_path = os.path.join(tmpdir, "Zc_out.mat")
        with open(mat_path, encoding="utf-8") as fh:
            return _parse_zc_mat(fh.read())


def _filament_counts(
    width_m: float, height_m: float, freq_hz: float, sigma_s_m: float, cap: int = 7
) -> tuple[int, int]:
    delta = math.sqrt(2.0 / (2.0 * math.pi * freq_hz * MU0 * sigma_s_m))
    nw = max(3, min(cap, int(math.ceil(width_m / (1.4 * delta))) | 1))
    nh = max(3, min(cap, int(math.ceil(height_m / (1.4 * delta))) | 1))
    return nw, nh


def _build_spiral_inp(
    outer_diam_um: float,
    trace_w_um: float,
    space_um: float,
    turns: float,
    cu_thick_um: float,
    underpass_gap_um: float,
    tsv_height_um: float,
    tsv_diam_um: float,
    fmin_hz: float,
    fmax_hz: float,
    ndec: float,
    temp_c: float,
    nw: int,
    nh: int,
    rw: float,
    rh: float,
    include_ground_plane: bool,
    gnd_seg: int,
    gnd_nh: int = RF_DEFAULT_GND_NH,
    gnd_rh: float = RF_DEFAULT_GND_RH,
) -> str:
    sigma_s_m = copper_sigma_s_per_m(temp_c)
    sigma_per_um = sigma_s_m * 1.0e-6
    pitch = trace_w_um + space_um
    n_sides = max(4, int(round(turns * 8)))
    lines = [
        "* 3D octagonal glass-interposer spiral with underpass, TSVs, and Cu ground return plane",
        ".units um",
        f".default sigma={sigma_per_um:.6g} rw={rw:.3f} rh={rh:.3f}",
    ]
    nodes: list[tuple[float, float, float]] = []
    r_outer = 0.5 * outer_diam_um - 0.5 * trace_w_um
    angle_step = math.pi / 4.0
    for k in range(n_sides + 1):
        turn_frac = k / 8.0
        r = r_outer - turn_frac * pitch
        if r < 1.2 * trace_w_um:
            break
        theta = k * angle_step
        nodes.append((r * math.cos(theta), r * math.sin(theta), 0.0))

    if len(nodes) < 5:
        raise ValueError("spiral geometry collapses inner radius")

    for idx, (x, y, z) in enumerate(nodes):
        lines.append(f"N{idx} x={x:.4f} y={y:.4f} z={z:.4f}")

    for idx in range(len(nodes) - 1):
        lines.append(
            f"E{idx} N{idx} N{idx + 1} w={trace_w_um:.4f} h={cu_thick_um:.4f} nwinc={nw} nhinc={nh}"
        )

    last_idx = len(nodes) - 1
    xi, yi, _ = nodes[last_idx]
    x0, y0, _ = nodes[0]
    z_under = -(underpass_gap_um + cu_thick_um)
    via_w = max(trace_w_um * 0.85, 4.0)
    exit_x = x0
    exit_y = y0 - max(pitch, trace_w_um * 1.5)
    lines.append(f"N_in_tsv x={x0:.4f} y={y0:.4f} z={-tsv_height_um:.4f}")
    lines.append(f"N_u0 x={xi:.4f} y={yi:.4f} z={z_under:.4f}")
    lines.append(f"N_u1 x={exit_x:.4f} y={exit_y:.4f} z={z_under:.4f}")
    lines.append(f"N_out_tsv x={exit_x:.4f} y={exit_y:.4f} z={-tsv_height_um:.4f}")

    tsv_sq = tsv_diam_um * math.sqrt(math.pi / 4.0)
    lines.append(f"E_tsv_in N_in_tsv N0 w={tsv_sq:.4f} h={tsv_sq:.4f} nwinc=3 nhinc=3")
    lines.append(
        f"E_via_in N{last_idx} N_u0 w={via_w:.4f} h={via_w:.4f} nwinc=3 nhinc=3"
    )
    lines.append(
        f"E_under N_u0 N_u1 w={trace_w_um:.4f} h={cu_thick_um:.4f} nwinc={nw} nhinc={nh}"
    )
    lines.append(
        f"E_tsv_out N_u1 N_out_tsv w={tsv_sq:.4f} h={tsv_sq:.4f} nwinc=3 nhinc=3"
    )

    if include_ground_plane:
        half_span = 1.15 * outer_diam_um
        z_gnd = -tsv_height_um - 5.0
        lines.extend(
            [
                f"G1 x1={-half_span:.2f} y1={-half_span:.2f} z1={z_gnd:.2f}",
                f"+  x2={half_span:.2f} y2={-half_span:.2f} z2={z_gnd:.2f}",
                f"+  x3={half_span:.2f} y3={half_span:.2f} z3={z_gnd:.2f}",
                f"+  thick=10.0 sigma={sigma_per_um:.6g} seg1={gnd_seg} seg2={gnd_seg} nhinc={gnd_nh} rh={gnd_rh:.3f}",
            ]
        )

    lines.append(".external N_in_tsv N_out_tsv port1")
    lines.append(f".freq fmin={fmin_hz:.6g} fmax={fmax_hz:.6g} ndec={ndec:.4g}")
    lines.append(".end")
    return "\n".join(lines) + "\n"


def solve_spiral_peec(
    outer_diam_um: float,
    trace_w_um: float,
    space_um: float,
    turns: float,
    cu_thick_um: float,
    underpass_gap_um: float,
    tsv_height_um: float,
    tsv_diam_um: float,
    freq_hz: float,
    temp_c: float = 25.0,
    nw: int = RF_DEFAULT_NW,
    nh: int = RF_DEFAULT_NH,
    rw: float = RF_DEFAULT_RW,
    rh: float = RF_DEFAULT_RH,
    include_ground_plane: bool = True,
    gnd_seg: int = RF_DEFAULT_GSEG,
    gnd_nh: int = RF_DEFAULT_GND_NH,
    gnd_rh: float = RF_DEFAULT_GND_RH,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> FastHenryResult:
    inp = _build_spiral_inp(
        outer_diam_um,
        trace_w_um,
        space_um,
        turns,
        cu_thick_um,
        underpass_gap_um,
        tsv_height_um,
        tsv_diam_um,
        freq_hz,
        freq_hz,
        1.0,
        temp_c,
        nw,
        nh,
        rw,
        rh,
        include_ground_plane,
        gnd_seg,
        gnd_nh,
        gnd_rh,
    )
    freqs, mats = run_fasthenry(inp, fasthenry_bin=fasthenry_bin)
    r_list = tuple(m[0][0].real for m in mats)
    l_list = tuple(m[0][0].imag / (2.0 * math.pi * f) for f, m in zip(freqs, mats))
    return FastHenryResult(
        freqs_hz=tuple(freqs), r_ohm=r_list, l_h=l_list, z_matrix_count=len(mats)
    )


def solve_spiral_dc_resistance(
    outer_diam_um: float,
    trace_w_um: float,
    space_um: float,
    turns: float,
    cu_thick_um: float,
    underpass_gap_um: float,
    tsv_height_um: float,
    tsv_diam_um: float,
    temp_c: float = 25.0,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> float:
    inp = _build_spiral_inp(
        outer_diam_um,
        trace_w_um,
        space_um,
        turns,
        cu_thick_um,
        underpass_gap_um,
        tsv_height_um,
        tsv_diam_um,
        1.0,
        1.0,
        1.0,
        temp_c,
        1,
        1,
        2.0,
        2.0,
        False,
        2,
        1,
        2.0,
    )
    _, mats = run_fasthenry(inp, fasthenry_bin=fasthenry_bin)
    return float(mats[0][0][0].real)


def solve_spiral_peec_sweep(
    outer_diam_um: float,
    trace_w_um: float,
    space_um: float,
    turns: float,
    cu_thick_um: float,
    underpass_gap_um: float,
    tsv_height_um: float,
    tsv_diam_um: float,
    fmin_hz: float,
    fmax_hz: float,
    ndec: float,
    temp_c: float = 25.0,
    nw: int = RF_DEFAULT_NW,
    nh: int = RF_DEFAULT_NH,
    rw: float = RF_DEFAULT_RW,
    rh: float = RF_DEFAULT_RH,
    include_ground_plane: bool = True,
    gnd_seg: int = RF_DEFAULT_GSEG,
    gnd_nh: int = RF_DEFAULT_GND_NH,
    gnd_rh: float = RF_DEFAULT_GND_RH,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> FastHenryResult:
    inp = _build_spiral_inp(
        outer_diam_um,
        trace_w_um,
        space_um,
        turns,
        cu_thick_um,
        underpass_gap_um,
        tsv_height_um,
        tsv_diam_um,
        fmin_hz,
        fmax_hz,
        ndec,
        temp_c,
        nw,
        nh,
        rw,
        rh,
        include_ground_plane,
        gnd_seg,
        gnd_nh,
        gnd_rh,
    )
    freqs, mats = run_fasthenry(inp, fasthenry_bin=fasthenry_bin)
    r_list = tuple(m[0][0].real for m in mats)
    l_list = tuple(m[0][0].imag / (2.0 * math.pi * f) for f, m in zip(freqs, mats))
    return FastHenryResult(
        freqs_hz=tuple(freqs), r_ohm=r_list, l_h=l_list, z_matrix_count=len(mats)
    )


def solve_air_solenoid_peec(
    mean_radius_mm: float,
    winding_len_mm: float,
    turns: int,
    wire_diam_mm: float,
    freq_hz: float,
    temp_c: float = 25.0,
    segs_per_turn: int = 12,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> FastHenryResult:
    sigma_s_m = copper_sigma_s_per_m(temp_c)
    sigma_per_mm = sigma_s_m * 1.0e-3
    eq_sq = wire_diam_mm * math.sqrt(math.pi / 4.0)
    nw, nh = _filament_counts(eq_sq * 1e-3, eq_sq * 1e-3, freq_hz, sigma_s_m, cap=5)
    total_segs = turns * segs_per_turn
    lines = [
        "* 3D air-core helical solenoid",
        ".units mm",
        f".default sigma={sigma_per_mm:.6g} rw=2.0 rh=2.0",
    ]
    for k in range(total_segs + 1):
        frac = k / float(total_segs)
        theta = 2.0 * math.pi * turns * frac
        x = mean_radius_mm * math.cos(theta)
        y = mean_radius_mm * math.sin(theta)
        z = -0.5 * winding_len_mm + winding_len_mm * frac
        lines.append(f"N{k} x={x:.5f} y={y:.5f} z={z:.5f}")
    for k in range(total_segs):
        lines.append(
            f"E{k} N{k} N{k + 1} w={eq_sq:.5f} h={eq_sq:.5f} nwinc={nw} nhinc={nh}"
        )
    lines.append(f".external N0 N{total_segs} coil")
    lines.append(f".freq fmin={freq_hz:.6g} fmax={freq_hz:.6g} ndec=1")
    lines.append(".end")

    freqs, mats = run_fasthenry("\n".join(lines) + "\n", fasthenry_bin=fasthenry_bin)
    r_list = tuple(m[0][0].real for m in mats)
    l_list = tuple(m[0][0].imag / (2.0 * math.pi * f) for f, m in zip(freqs, mats))
    return FastHenryResult(
        freqs_hz=tuple(freqs), r_ohm=r_list, l_h=l_list, z_matrix_count=len(mats)
    )
