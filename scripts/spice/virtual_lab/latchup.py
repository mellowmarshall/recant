from dataclasses import replace

from .engine import Netlist, SpiceError, Trace, model_header, run_deck
from .package import emit_esd

WELLS_OHM = (500.0, 100.0, 50.0, 20.0)
INJECT_A = tuple(s * a for s in (-1, 1) for a in (1e-3, 3e-3, 10e-3, 30e-3, 100e-3))
SOLVER = "method=gear gmin=1e-11 reltol=1e-3 abstol=1e-9 vntol=1e-5 chgtol=1e-13"


def inject(paths, case, tag, amps):
    net = Netlist()
    net.raw(f"Vio vioa 0 PWL(0 0 1u {case.vio})", "Rpad d_tk0 0 1k")
    net.raw(f"Iinj 0 d_tk0 PWL(0 0 2u 0 2.1u {amps:.6g} 12u {amps:.6g} 12.1u 0)")
    emit_esd(net, "tk0", case)
    saves, control = [*net.saves(), "i(vio)"], ["tran 10n 20u 0 20n"]
    header = model_header(paths, case.corner)
    data, _ = run_deck(paths, tag, header, net.lines, saves, control, 40, SOLVER)
    trace = Trace(data)
    held = float(-trace.at(trace.i("vio"), 19e-6))
    return {
        "held_mA": 1e3 * held,
        "latched": held > 1e-4,
        "pad_V": float(trace.at(trace.v("d_tk0"), 10e-6)),
    }


def sweep(paths, case):
    out = []
    for well_ohm in WELLS_OHM:
        for amps in INJECT_A:
            tag = f"lu_{case.corner}_{int(well_ohm)}_{amps * 1e3:g}"
            row = {"tag": tag, "corner": case.corner, "well_ohm": well_ohm}
            row["inject_mA"] = 1e3 * amps
            try:
                row.update(inject(paths, replace(case, well_ohm=well_ohm), tag, amps))
            except SpiceError as error:
                row.update(latched=None, error=str(error)[:200])
            out.append(row)
    return out
