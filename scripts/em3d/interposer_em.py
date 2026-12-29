from __future__ import annotations

import math
from dataclasses import asdict, dataclass

from .fasthenry import (
    DEFAULT_FASTHENRY_BIN,
    RF_DEFAULT_GND_NH,
    RF_DEFAULT_GND_RH,
    RF_DEFAULT_GSEG,
    RF_DEFAULT_NH,
    RF_DEFAULT_NW,
    RF_DEFAULT_RH,
    RF_DEFAULT_RW,
    RF_FINE_GND_NH,
    RF_FINE_GND_RH,
    RF_FINE_GSEG,
    RF_FINE_NH,
    RF_FINE_NW,
    RF_FINE_RH,
    RF_FINE_RW,
    solve_spiral_dc_resistance,
    solve_spiral_peec,
    solve_spiral_peec_sweep,
)
from .interposer_cap_fem import extract_overlap_cap_fem, extract_spiral_caps_axisym_fem


@dataclass(frozen=True)
class InterposerCoilDesign:
    outer_diam_um: float
    trace_w_um: float
    space_um: float
    turns: float
    cu_thick_um: float
    glass_thick_um: float
    underpass_gap_um: float
    tsv_diam_um: float
    freq_hz: float = 500.0e6
    substrate: str = "glass"
    temp_c: float = 25.0
    si_oxide_um: float = 6.0


@dataclass(frozen=True)
class InterposerCoilResult:
    l_peec_nh: float
    r_dc_ohm: float
    r_peec_ohm: float
    l_eff_nh: float
    r_eff_ohm: float
    c_sub_ff: float
    c_tt_ff: float
    c_ov_ff: float
    c_par_ff: float
    q_factor: float
    srf_ghz: float
    footprint_mm2: float
    inner_diam_um: float

    def to_dict(self) -> dict[str, float]:
        return asdict(self)


def _pi_network_impedance(
    omega: float,
    l_peec: float,
    r_peec: float,
    c_s: float,
    c_sub_port: float,
    substrate: str,
    outer_diam_m: float,
    sub_thick_m: float,
) -> complex:
    r_eddy = 0.0
    if substrate == "silicon":
        rho_si = 0.10
        t_eff = min(sub_thick_m, 0.35 * outer_diam_m)
        r_eddy = 0.35 * ((omega * l_peec) ** 2) * t_eff / (4.0 * math.pi * rho_si)
    z_series = complex(r_peec + r_eddy, omega * l_peec)
    y_series = 1.0 / z_series + complex(0.0, omega * c_s)
    if substrate == "silicon":
        c_ox = c_sub_port
        c_si = 0.18 * c_sub_port
        r_si = 1.0 / (2.0 * math.pi * 1.0e9 * max(c_si, 1.0e-18) * 1.45)
        y_si = complex(1.0 / r_si, omega * c_si)
        z_sub = 1.0 / complex(0.0, omega * max(c_ox, 1.0e-18)) + 1.0 / y_si
        y_sub = 1.0 / z_sub
    else:
        tan_d_glass = 0.0030
        y_sub = complex(omega * c_sub_port * tan_d_glass, omega * c_sub_port)
    return 1.0 / (y_series + y_sub)


def _assemble_interposer_result(
    design: InterposerCoilDesign,
    freq_hz: float,
    l_peec: float,
    r_peec: float,
    r_dc: float,
    c_sub_total: float,
    c_tt_eff: float,
    c_ov: float,
    inner_diam_um: float,
) -> InterposerCoilResult:
    c_s = c_ov + c_tt_eff
    c_sub_port = 0.5 * c_sub_total
    c_par = c_s + c_sub_port

    omega = 2.0 * math.pi * freq_hz
    z_in = _pi_network_impedance(
        omega,
        l_peec,
        r_peec,
        c_s,
        c_sub_port,
        design.substrate,
        design.outer_diam_um * 1.0e-6,
        design.glass_thick_um * 1.0e-6,
    )
    l_eff = z_in.imag / omega
    r_eff = z_in.real
    q_val = max(0.0, z_in.imag / max(z_in.real, 1.0e-12))

    damp = max(0.05, 1.0 - (r_peec * r_peec * c_par) / max(l_peec, 1.0e-18))
    srf_hz = math.sqrt(damp) / (2.0 * math.pi * math.sqrt(max(l_peec * c_par, 1.0e-30)))
    return InterposerCoilResult(
        l_peec_nh=l_peec * 1.0e9,
        r_dc_ohm=r_dc,
        r_peec_ohm=r_peec,
        l_eff_nh=l_eff * 1.0e9,
        r_eff_ohm=r_eff,
        c_sub_ff=c_sub_total * 1.0e15,
        c_tt_ff=c_tt_eff * 1.0e15,
        c_ov_ff=c_ov * 1.0e15,
        c_par_ff=c_par * 1.0e15,
        q_factor=q_val,
        srf_ghz=srf_hz * 1.0e-9,
        footprint_mm2=(design.outer_diam_um * 1.0e-3) ** 2,
        inner_diam_um=inner_diam_um,
    )


def solve_interposer_coil(
    design: InterposerCoilDesign,
    nw: int = RF_DEFAULT_NW,
    nh: int = RF_DEFAULT_NH,
    rw: float = RF_DEFAULT_RW,
    rh: float = RF_DEFAULT_RH,
    gnd_seg: int = RF_DEFAULT_GSEG,
    gnd_nh: int = RF_DEFAULT_GND_NH,
    gnd_rh: float = RF_DEFAULT_GND_RH,
    include_ground_plane: bool = True,
    cap_mesh_scale: float = 1.8,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> InterposerCoilResult:
    pitch_um = design.trace_w_um + design.space_um
    inner_diam_um = design.outer_diam_um - 2.0 * design.turns * pitch_um
    if inner_diam_um < 2.5 * design.trace_w_um:
        raise ValueError(f"invalid spiral inner diameter {inner_diam_um:.1f} um")

    fh = solve_spiral_peec(
        outer_diam_um=design.outer_diam_um,
        trace_w_um=design.trace_w_um,
        space_um=design.space_um,
        turns=design.turns,
        cu_thick_um=design.cu_thick_um,
        underpass_gap_um=design.underpass_gap_um,
        tsv_height_um=design.glass_thick_um,
        tsv_diam_um=design.tsv_diam_um,
        freq_hz=design.freq_hz,
        temp_c=design.temp_c,
        nw=nw,
        nh=nh,
        rw=rw,
        rh=rh,
        include_ground_plane=include_ground_plane,
        gnd_seg=gnd_seg,
        gnd_nh=gnd_nh,
        gnd_rh=gnd_rh,
        fasthenry_bin=fasthenry_bin,
    )
    r_dc = solve_spiral_dc_resistance(
        outer_diam_um=design.outer_diam_um,
        trace_w_um=design.trace_w_um,
        space_um=design.space_um,
        turns=design.turns,
        cu_thick_um=design.cu_thick_um,
        underpass_gap_um=design.underpass_gap_um,
        tsv_height_um=design.glass_thick_um,
        tsv_diam_um=design.tsv_diam_um,
        temp_c=design.temp_c,
        fasthenry_bin=fasthenry_bin,
    )
    c_sub_total, c_tt_eff = extract_spiral_caps_axisym_fem(
        design, mesh_scale=cap_mesh_scale
    )
    c_ov = extract_overlap_cap_fem(design, mesh_scale=cap_mesh_scale)
    return _assemble_interposer_result(
        design,
        design.freq_hz,
        fh.l_h[0],
        fh.r_ohm[0],
        r_dc,
        c_sub_total,
        c_tt_eff,
        c_ov,
        inner_diam_um,
    )


def solve_interposer_coil_sweep(
    design: InterposerCoilDesign,
    fmin_hz: float = 2.5e8,
    fmax_hz: float = 1.0e9,
    ndec: float = 4.0,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> list[tuple[float, InterposerCoilResult]]:
    pitch_um = design.trace_w_um + design.space_um
    inner_diam_um = design.outer_diam_um - 2.0 * design.turns * pitch_um
    if inner_diam_um < 2.5 * design.trace_w_um:
        raise ValueError(f"invalid spiral inner diameter {inner_diam_um:.1f} um")
    fh = solve_spiral_peec_sweep(
        outer_diam_um=design.outer_diam_um,
        trace_w_um=design.trace_w_um,
        space_um=design.space_um,
        turns=design.turns,
        cu_thick_um=design.cu_thick_um,
        underpass_gap_um=design.underpass_gap_um,
        tsv_height_um=design.glass_thick_um,
        tsv_diam_um=design.tsv_diam_um,
        fmin_hz=fmin_hz,
        fmax_hz=fmax_hz,
        ndec=ndec,
        temp_c=design.temp_c,
        include_ground_plane=True,
        fasthenry_bin=fasthenry_bin,
    )
    r_dc = solve_spiral_dc_resistance(
        outer_diam_um=design.outer_diam_um,
        trace_w_um=design.trace_w_um,
        space_um=design.space_um,
        turns=design.turns,
        cu_thick_um=design.cu_thick_um,
        underpass_gap_um=design.underpass_gap_um,
        tsv_height_um=design.glass_thick_um,
        tsv_diam_um=design.tsv_diam_um,
        temp_c=design.temp_c,
        fasthenry_bin=fasthenry_bin,
    )
    c_sub_total, c_tt_eff = extract_spiral_caps_axisym_fem(design, mesh_scale=1.8)
    c_ov = extract_overlap_cap_fem(design, mesh_scale=1.8)
    out: list[tuple[float, InterposerCoilResult]] = []
    for f_hz, l_h, r_ohm in zip(fh.freqs_hz, fh.l_h, fh.r_ohm):
        res = _assemble_interposer_result(
            design, f_hz, l_h, r_ohm, r_dc, c_sub_total, c_tt_eff, c_ov, inner_diam_um
        )
        out.append((f_hz, res))
    return out


def measure_rf_mesh_error(
    design: InterposerCoilDesign,
    std_res: InterposerCoilResult | None = None,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, float]:
    std = (
        std_res
        if std_res is not None
        else solve_interposer_coil(design, fasthenry_bin=fasthenry_bin)
    )
    fine = solve_interposer_coil(
        design,
        nw=RF_FINE_NW,
        nh=RF_FINE_NH,
        rw=RF_FINE_RW,
        rh=RF_FINE_RH,
        gnd_seg=RF_FINE_GSEG,
        gnd_nh=RF_FINE_GND_NH,
        gnd_rh=RF_FINE_GND_RH,
        cap_mesh_scale=2.6,
        fasthenry_bin=fasthenry_bin,
    )
    l_err = float(
        abs(std.l_peec_nh - fine.l_peec_nh) / max(fine.l_peec_nh, 1.0e-12) * 100.0
    )
    r_err = float(
        abs(std.r_peec_ohm - fine.r_peec_ohm) / max(fine.r_peec_ohm, 1.0e-12) * 100.0
    )
    c_err = float(
        abs(std.c_par_ff - fine.c_par_ff) / max(fine.c_par_ff, 1.0e-12) * 100.0
    )
    q_err = float(
        abs(std.q_factor - fine.q_factor) / max(fine.q_factor, 1.0e-12) * 100.0
    )
    srf_err = float(
        abs(std.srf_ghz - fine.srf_ghz) / max(fine.srf_ghz, 1.0e-12) * 100.0
    )
    max_err = float(max(l_err, r_err, c_err, q_err, srf_err))
    return {
        "std_q": round(std.q_factor, 3),
        "fine_q": round(fine.q_factor, 3),
        "l_mesh_err_pct": round(l_err, 4),
        "r_mesh_err_pct": round(r_err, 4),
        "c_mesh_err_pct": round(c_err, 4),
        "q_mesh_err_pct": round(q_err, 4),
        "srf_mesh_err_pct": round(srf_err, 4),
        "max_mesh_err_pct": round(max_err, 4),
    }


def verify_rf_mesh_convergence(
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, object]:
    checks: dict[str, dict[str, float]] = {}
    max_err = 0.0
    for f_mhz in (250, 1000):
        d = InterposerCoilDesign(
            outer_diam_um=1600.0,
            trace_w_um=90.0,
            space_um=35.0,
            turns=2.5,
            cu_thick_um=22.0,
            glass_thick_um=360.0,
            underpass_gap_um=18.0,
            tsv_diam_um=40.0,
            freq_hz=float(f_mhz) * 1.0e6,
            substrate="glass",
        )
        m = measure_rf_mesh_error(d, fasthenry_bin=fasthenry_bin)
        checks[f"{f_mhz}mhz"] = m
        max_err = max(max_err, m["max_mesh_err_pct"])
    return {
        "std_mesh": f"{RF_DEFAULT_NW}x{RF_DEFAULT_NH}_gseg{RF_DEFAULT_GSEG}_gnh{RF_DEFAULT_GND_NH}",
        "fine_mesh": f"{RF_FINE_NW}x{RF_FINE_NH}_gseg{RF_FINE_GSEG}_gnh{RF_FINE_GND_NH}",
        "ground_plane_role": "induced_eddy_plane_not_port_return",
        "checks": checks,
        "max_mesh_err_pct": round(max_err, 4),
    }


def compare_glass_vs_silicon(
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, object]:
    compact_g = InterposerCoilDesign(
        outer_diam_um=1400.0,
        trace_w_um=65.0,
        space_um=25.0,
        turns=2.5,
        cu_thick_um=20.0,
        glass_thick_um=380.0,
        underpass_gap_um=16.0,
        tsv_diam_um=40.0,
        freq_hz=500.0e6,
        substrate="glass",
    )
    compact_si = InterposerCoilDesign(
        outer_diam_um=1400.0,
        trace_w_um=65.0,
        space_um=25.0,
        turns=2.5,
        cu_thick_um=20.0,
        glass_thick_um=380.0,
        underpass_gap_um=16.0,
        tsv_diam_um=40.0,
        freq_hz=500.0e6,
        substrate="silicon",
        si_oxide_um=4.0,
    )
    res_g = solve_interposer_coil(compact_g, fasthenry_bin=fasthenry_bin)
    res_s = solve_interposer_coil(compact_si, fasthenry_bin=fasthenry_bin)
    ratio = res_g.q_factor / max(res_s.q_factor, 1.0e-9)
    return {
        "glass_500mhz": res_g.to_dict(),
        "silicon_500mhz": res_s.to_dict(),
        "q_gain_glass_over_si": round(ratio, 3),
    }
