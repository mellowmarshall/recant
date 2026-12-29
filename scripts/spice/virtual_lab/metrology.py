from dataclasses import replace

import numpy as np

from .engine import Netlist, SpiceError, Trace, ledger, model_header, run_deck
from .measure import (
    cycle_table,
    energy,
    fundamental,
    launch_release,
    phase_edges,
    stress,
    words,
)
from .package import emit_esd
from .silicon import SLOTS_PER_ROW, run_dot

SKEWS_PS = (-1000, -100, 100, 1000)
WELLS_OHM = (500.0, 100.0, 50.0, 20.0)
INJECT_A = (-1e-3, -3e-3, -10e-3, -30e-3, -100e-3, 100e-3)


def shifted(trace, wave, shift_s):
    return np.interp(trace.t - shift_s, trace.t, wave)


def analyse_drive(net, trace, case, meta, skip=3):
    period = 1 / case.freq_hz
    drops = launch_release(trace, case)
    out = {
        "tag": case.tag,
        "case": case.record(),
        "meta": meta,
        "release_s": drops,
        "started": True,
    }
    first = (int(np.ceil(case.enable_s / period)) + skip) * period
    count = int((trace.t[-1] - first) / period)
    a, b = first, first + count * period
    board = [f"tk{k}" if case.jumper else f"cj{k}" for k in range(4)]
    out["window_cycles"] = count
    amps = [(trace.v(f"sh{k}") - trace.v(board[k])) / case.shunt_ohm for k in range(4)]
    volts = [trace.v(board[k]) - trace.v("pgnd") for k in range(4)]
    out["ports"] = []
    for k in range(4):
        ratio = fundamental(trace, amps[k], case.freq_hz, a, b) / fundamental(
            trace, volts[k], case.freq_hz, a, b
        )
        out["ports"].append(
            {
                "C_pF": ratio.imag / (2 * np.pi * case.freq_hz) * 1e12,
                "G_uS": ratio.real * 1e6,
            }
        )
    scale = 1e15 / (count * case.rows * SLOTS_PER_ROW)
    rail = trace.work(trace.v("vdd"), trace.i("vam"), a, b) * scale
    die = (
        sum(
            trace.work(trace.v(f"d_ck{k}"), trace.i(f"vclk{k}"), a, b) for k in range(4)
        )
        * scale
    )
    bench = sum(trace.work(volts[k], amps[k], a, b) for k in range(4)) * scale
    skewed = {}
    for skew in SKEWS_PS:
        moved = [shifted(trace, amp, skew * 1e-12) for amp in amps]
        skewed[str(skew)] = (
            rail + sum(trace.work(volts[k], moved[k], a, b) for k in range(4)) * scale
        )
    out["drive"] = {
        "true_core_fJ": rail + die,
        "rail_fJ": rail,
        "clock_fJ": die,
        "bench_fJ": rail + bench,
        "bench_skewed_fJ": skewed,
    }
    peaks = [(n + 0.25) * period for n in range(int(first / period), int(b / period))]
    out["logic"] = words(trace, [p for p in peaks if a <= p <= b], case.vdd)
    out["steady"] = stress(trace, case, a, b)
    out["startup"] = stress(trace, case, case.enable_s, case.enable_s + 2 * period)
    out["energy"] = energy(net, trace, a, b, count, case)
    out["energy"]["residual_pct"] = ledger(net, trace, a, b)["residual_pct"]
    out["freq_MHz"], out["slips"] = case.freq_hz * 1e-6, 0
    out["passed"] = bool(
        not out["logic"]["word_errors"] and not out["logic"]["bad_rails"]
    )
    return out


def direction(net, trace, case, out):
    level, period = case.vdd / 2, 1 / case.freq_hz
    drops = launch_release(trace, case)
    flips = trace.crossings(trace.v("gate"), level, True, case.enable_s)
    out["direction"] = {"gate_events": len(flips)}
    if drops["init"] is None or len(flips) != 1:
        out["passed"] = False
        return out
    when = float(flips[0])
    up, down = phase_edges(trace, case, drops["init"] - 5e-9)
    rows = cycle_table(up, down, period)
    peaks = np.array([r["peak"] for r in rows])
    turn = int(np.nanargmin(np.abs(peaks - when)))
    first = words(trace, peaks[:1], case.vdd)["first"] or 0
    path = [first + i if i <= turn else first + 2 * turn - i for i in range(len(peaks))]
    keep = [
        i
        for i in range(len(peaks))
        if np.isfinite(peaks[i]) and abs(peaks[i] - when) > 0.2 * period
    ]
    logic = words(trace, peaks[keep], case.vdd, [path[i] for i in keep])
    ends = [i for i in keep if path[i] <= first]
    logic["first"] = first
    book = stress(trace, case, when - 0.1 * period, when + 0.1 * period)
    out["direction"].update(
        gate_us=when * 1e6,
        turn_cycle=turn,
        forward=turn,
        reverse=len(peaks) - 1 - turn,
        returned_home=bool(ends),
        split_mV=1e3 * float(trace.at(trace.v("d_ck1") - trace.v("d_ck3"), when)),
        s0_ratio=float(trace.at(trace.v("d_ck0"), when)) / case.vdd,
        home=[list(w) for w in run_dot(first)],
    )
    out["direction"]["stress"] = book
    out["logic"] = logic
    out["slips"] = sum(not r["clean"] for r in rows[2:])
    out["passed"] = bool(
        not out["slips"]
        and not logic["word_errors"]
        and not logic["bad_rails"]
        and ends
    )
    return out


def latchup(paths, case, tag, amps, well_ohm):
    net = Netlist()
    net.raw(f"Vio vioa 0 PWL(0 0 1u {case.vio})", "Rpad d_tk0 0 1k")
    net.raw(f"Iinj 0 d_tk0 PWL(0 0 2u 0 2.1u {amps:.6g} 12u {amps:.6g} 12.1u 0)")
    emit_esd(net, "tk0", replace(case, well_ohm=well_ohm))
    saves = [*net.saves(), "i(vio)"]
    data, meta = run_deck(
        paths,
        tag,
        model_header(paths, case.corner),
        net.lines,
        saves,
        ["tran 10n 20u 0 20n"],
        40,
        "method=gear gmin=1e-11 reltol=1e-3 abstol=1e-9 vntol=1e-5 chgtol=1e-13",
    )
    trace = Trace(data)
    held = float(-trace.at(trace.i("vio"), 19e-6))
    return {
        "tag": tag,
        "inject_mA": 1e3 * amps,
        "well_ohm": well_ohm,
        "held_mA": 1e3 * held,
        "latched": held > 1e-4,
        "pad_V": float(trace.at(trace.v("d_tk0"), 10e-6)),
        "wall_s": meta["wall_s"],
    }


def latchup_sweep(paths, case):
    out = []
    for well_ohm in WELLS_OHM:
        for amps in INJECT_A:
            tag = f"lu_{case.corner}_{int(well_ohm)}_{amps * 1e3:g}"
            try:
                row = latchup(paths, case, tag, amps, well_ohm)
            except SpiceError as error:
                row = {
                    "tag": tag,
                    "inject_mA": 1e3 * amps,
                    "well_ohm": well_ohm,
                    "latched": None,
                    "error": str(error)[:200],
                }
            out.append({"corner": case.corner, **row})
    return out
