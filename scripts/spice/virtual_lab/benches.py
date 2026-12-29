from math import pi

import numpy as np

from . import coils
from .board import emit_board
from .control import emit_observer
from .engine import Netlist, SpiceError, Trace, model_header, run_deck
from .latchup import sweep
from .measure import fundamental
from .package import CLOCK_PADS, emit_esd, emit_package
from .twin import Case

SUPPLY = {"TT": 1.8, "SS": 1.9, "FF": 1.6}
COIL_TEMPS = (-40, 27, 125)
IO_STATES = {"on": (3.3, 0.1), "grounded": (0.0, 0.1), "floating": (0.0, 1e6)}


def attempt(row, measure):
    try:
        row.update(measure())
    except SpiceError as error:
        row["error"] = str(error)[-200:]
    return row


def buffer_bench(paths, args):
    del args
    rows = []
    for corner, vdd in SUPPLY.items():
        net, case = Netlist(), Case("buffer", corner=corner, sentinel=False)
        net.source("io", "vioa", "0", "3.3", "io_supply")
        net.raw(f"Vin lf0x 0 SIN({vdd / 2} {vdd / 2} 1e6)", "Vgate lf0x lf0 0")
        emit_esd(net, "obs", case)
        emit_observer(net)
        net.raw("Lw d_obs b_obs 2n", "Cb b_obs 0 2p", "Rt b_obs tip 50")
        net.raw("Cp tip 0 10p", "Rp tip 0 10Meg")
        saves = [*net.saves(), "v(lf0)", "v(tip)", "i(vgate)"]

        def measure():
            data, _ = run_deck(
                paths,
                f"buffer_{corner}",
                model_header(paths, corner),
                net.lines,
                saves,
                ["tran 5n 6u 0 5n"],
                30,
                "method=gear reltol=1e-4 abstol=1e-10",
            )
            trace, a, b = Trace(data), 2e-6, 6e-6
            tone = [
                fundamental(trace, wave, 1e6, a, b)
                for wave in (trace.v("lf0"), trace.v("tip"), trace.i("vgate"))
            ]
            return {
                "gain": abs(tone[1] / tone[0]),
                "phase_deg": float(np.angle(tone[1] / tone[0], deg=True)),
                "input_fF": 1e15 * (tone[2] / tone[0]).imag / (2 * pi * 1e6),
                "io_uA": -1e6 * trace.integral(trace.i("vio"), a, b) / (b - a),
            }

        rows.append(attempt({"corner": corner, "vdd": vdd}, measure))
    return rows


def io_bench(paths, args):
    del args
    rows = []
    for corner, vdd in SUPPLY.items():
        for state, (vio, ohm) in IO_STATES.items():
            case = Case(
                f"io_{corner}_{state}",
                corner=corner,
                vdd=vdd,
                vio=vio,
                vio_ohm=ohm,
                tank="none",
                drive=True,
                ramp_s=2e-6,
            )
            net = Netlist()
            emit_board(net, case)
            emit_package(net, case)
            net.raw("Rcore d_vcore 0 1e6", "Rpil d_vpil 0 1e6")

            def measure():
                data, _ = run_deck(
                    paths,
                    case.tag,
                    model_header(paths, corner),
                    net.lines,
                    net.saves(),
                    ["tran 5n 10u 0 5n"],
                    60,
                    "method=gear maxord=2 reltol=1e-3 abstol=1e-7 vntol=1e-5 gmin=1e-11",
                )
                trace = Trace(data)
                late = trace.t > 6e-6
                pad = trace.v("d_ck0")[late]
                peaks = [np.abs(trace.i(f"vesd_{k}")[late]).max() for k in CLOCK_PADS]
                return {
                    "pad_max_V": float(pad.max()),
                    "esd_peak_mA": 1e3 * float(max(peaks)),
                    "rail_V": float(np.mean(trace.v("vioa")[late])),
                }

            rows.append(attempt({"corner": corner, "vdd_io": state}, measure))
    return rows


def coil_row(paths, tag, coil, f_hz=1.0e6):
    net = Netlist()
    net.raw("Vport p 0 dc 0 ac 1")
    coils.emit_single(net, 0, "p", "0", coil)
    header = model_header(paths, "TT", coil.temp_c)

    def admittance(suffix, control):
        data, _ = run_deck(
            paths, f"ac_{tag}_{suffix}", header, net.lines, ["i(vport)"], [control], 15
        )
        return data["frequency"].real, -data["i(vport)"]

    _, y = admittance("q", f"ac lin 1 {f_hz:.12g} {f_hz:.12g}")
    z = 1 / y[0]
    f, y = admittance("srf", f"ac dec 4000 {f_hz:.6g} {100 * f_hz:.6g}")
    return {
        "port_q_live": z.imag / z.real,
        "port_q_model": coil.port_q,
        "srf_live_MHz": 1e-6 * f[int(np.argmin(np.abs(y)))],
        "srf_model_MHz": 1e-6 * coil.srf_hz,
        "rcore_ohm": coil.rcore_ohm,
        "l_uH": 1e6 * coil.l_h,
        "r_ac_ohm": coil.rac_ohm,
        "c_p_pF": 1e12 * coil.cp_f,
    }


def coil_bench(paths, args):
    rows = []
    for kind in coils.DESIGNS:
        for temp in COIL_TEMPS:
            coil, tag = coils.wind(kind, temp, 196e-6), f"{kind}_{temp}"
            rows.append(attempt({"coil": tag}, lambda: coil_row(paths, tag, coil)))
    for name in coils.verified_ids(args.coil_json) if args.coil_json else ():
        coil = coils.from_em3d(args.coil_json, 27, name)
        record = coils.select_record(coils.read_document(args.coil_json), name)
        q_eff = record["q_eff"]
        row = attempt(
            {"coil": name, "q_eff": q_eff, "q_winding": record.get("q_winding")},
            lambda: coil_row(paths, name, coil, record["f_hz"]),
        )
        row["q_error_pct"] = 100 * (row.get("port_q_live", 0) / q_eff - 1)
        rows.append(row)
    return rows


def latchup_bench(paths, args):
    del args
    return [r for corner in SUPPLY for r in sweep(paths, Case("lu", corner=corner))]


BENCHES = {
    "buffer": buffer_bench,
    "io_fault": io_bench,
    "coil_ac": coil_bench,
    "latchup": latchup_bench,
}
