import numpy as np

from .endurance import stability
from .energy import closes, energy, judge
from .measure import (
    cycle_table,
    fundamental,
    launch_release,
    phase_edges,
    stress,
    words,
)
from .silicon import SLOTS_PER_ROW

SKEWS_PS = (-1000, -100, 100, 1000)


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
    if count < 1:
        return judge(out, window=False)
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
    peaks = [first + (n + 0.25) * period for n in range(count)]
    out["logic"] = words(trace, peaks, case.vdd, stimulus=case.stimulus)
    out["steady"] = stress(trace, case, a, b)
    out["startup"] = stress(trace, case, case.enable_s, case.enable_s + 2 * period)
    out["energy"] = energy(net, trace, a, b, count, case)
    out["freq_MHz"], out["slips"] = case.freq_hz * 1e-6, 0
    if case.endurance_required or case.stimulus == "all_zero" or case.tank != "none":
        up, down = phase_edges(trace, case, a)
        rows = cycle_table(up, down, period)
        out["slips"] = sum(not r["clean"] for r in rows)
        out["stability"] = stability(net, trace, case, rows, up)
    judge(
        out,
        logic=not out["logic"]["word_errors"] and not out["logic"]["bad_rails"],
        energy=closes(out["energy"]),
    )
    if case.jumper:
        judge(out, calibration=all(p["C_pF"] > 0 for p in out["ports"]))
    return out
