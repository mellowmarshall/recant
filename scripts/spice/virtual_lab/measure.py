import numpy as np

from .endurance import LATE_CYCLES, stability
from .energy import closes, energy, judge
from .package import CLOCK_PADS
from .silicon import decode, rail_errors, run_dot

FORWARD_V = 0.2
ENERGY_CYCLES = 12


def phase_edges(trace, case, release):
    level = case.vdd / 2
    up = [trace.crossings(trace.v(f"d_ck{k}"), level, True, release) for k in range(4)]
    down = [
        trace.crossings(trace.v(f"d_ck{k}"), level, False, release) for k in range(4)
    ]
    return up, down


def cycle_table(up, down, period):
    rows = []
    for a, b in zip(up[0], up[0][1:]):
        marks, clean = [a], 0.70 * period < b - a < 1.35 * period
        for k in (1, 2, 3):
            hits = up[k][(up[k] >= a) & (up[k] < b)]
            clean &= len(hits) == 1
            marks.append(hits[0] if len(hits) else np.nan)
        marks.append(b)
        gaps = np.diff(marks) * 360 / (b - a)
        clean = bool(clean and np.all(gaps > 0))
        fall = down[0][(down[0] > a) & (down[0] < a + 0.85 * (b - a))]
        peak = (a + fall[0]) / 2 if len(fall) == 1 else np.nan
        rows.append({"start": a, "stop": b, "clean": clean, "gaps": gaps, "peak": peak})
    return rows


def rotation(rows, count=4):
    lag = []
    for row in rows[1 : 1 + count]:
        first = row["gaps"][0]
        lag.append(np.nan if not np.isfinite(first) else first % 360)
    known = [x for x in lag if np.isfinite(x)]
    if not known:
        return "none"
    middle = float(np.median(known))
    return (
        "forward" if 45 < middle < 135 else "reverse" if 225 < middle < 315 else "mixed"
    )


def fundamental(trace, wave, freq, a, b):
    turn = np.exp(-2j * np.pi * freq * trace.t)
    return (
        2
        / (b - a)
        * complex(
            trace.integral(wave * turn.real, a, b),
            trace.integral(wave * turn.imag, a, b),
        )
    )


def phase_error(trace, nodes, freq, a, b):
    base = [
        np.angle(fundamental(trace, trace.v(n), freq, a, b), deg=True) for n in nodes
    ]
    return [float((base[k] - base[0] + 90 * k + 180) % 360 - 180) for k in range(4)]


def words(trace, times, vdd, path=None, stimulus="active"):
    first, wrong, bad, worst, checks = None, 0, 0, 0.0, 0
    for i, when in enumerate(times):

        def at(node):
            return float(trace.at(trace.v(node), when))

        errors = rail_errors(at, vdd)
        worst, checks = max(worst, max(errors)), checks + len(errors)
        bad += sum(not np.isfinite(e) or e >= 0.12 * vdd for e in errors)
        got = decode(at)
        if stimulus == "all_zero":
            wrong += got != ((0, 0),) * 3
        elif path is not None:
            wrong += got != run_dot(path[i])
        elif first is None:
            first = next((n for n in range(48) if run_dot(n) == got), None)
            wrong += first is None
            first = first or 0
        else:
            wrong += got != run_dot(first + i)
    return {
        "first": first,
        "words": len(times),
        "word_errors": wrong,
        "bad_rails": bad,
        "rail_checks": checks,
        "worst_rail_mV": 1e3 * worst,
    }


def stress(trace, case, a, b):
    lo, hi = np.searchsorted(trace.t, [a, b])
    cut = slice(lo, max(hi, lo + 2))
    out = {
        "bounce_mV": 1e3 * float(np.ptp(trace.v("pgnd")[cut])),
        "bounce_peak_mV": 1e3 * float(np.abs(trace.v("pgnd")[cut]).max()),
    }
    low, high, inject, wells, subs, charge = 1e9, -1e9, 0.0, 0.0, 0.0, 0.0
    for name in CLOCK_PADS:
        pad, amp = trace.v(f"d_{name}")[cut], trace.i(f"vesd_{name}")[cut]
        low, high = min(low, float(pad.min())), max(high, float(pad.max()))
        below, above = pad < -FORWARD_V, pad > trace.v("vioa")[cut] + FORWARD_V
        conduct = np.where(below, np.minimum(amp, 0), 0) + np.where(
            above, np.maximum(amp, 0), 0
        )
        inject = max(inject, float(np.abs(conduct).max()))
        charge += abs(float(np.trapezoid(conduct, trace.t[cut])))
        if case.sentinel:
            wells = max(
                wells, float((trace.v("vioa") - trace.v(f"nw_{name}"))[cut].max())
            )
            subs = max(subs, float(trace.v(f"ps_{name}")[cut].max()))
    plates = min(
        float(trace.v(f"bt{k}{b}")[cut].min()) for k in range(4) for b in range(5)
    )
    out.update(
        pad_min_mV=1e3 * low,
        pad_max_mV=1e3 * high,
        esd_inject_mA=1e3 * inject,
        esd_charge_fC=1e15 * charge,
    )
    out.update(
        well_drop_mV=1e3 * wells, sub_rise_mV=1e3 * subs, plate_min_mV=1e3 * plates
    )
    out["vdd_min_V"] = float(trace.v("vdd")[cut].min())
    out["vdd_max_V"] = float(trace.v("vdd")[cut].max())
    return out


def launch_release(trace, case):
    level = case.vdd / 2
    drops = {}
    for name in ("init", "ld"):
        hits = trace.crossings(trace.v(name), level, False, case.enable_s)
        drops[name] = float(hits[-1]) if len(hits) else None
    return drops


def idle_state(trace, case):
    a, b = case.ramp_s + 1e-7, max(case.enable_s, case.ramp_s + 1e-6)
    lo, hi = np.searchsorted(trace.t, [a, b])
    pads = [trace.v(f"d_ck{k}")[lo:hi] for k in range(4)]
    return {
        "swing_V": max(float(np.ptp(p)) for p in pads),
        "pad_max_V": max(float(p.max()) for p in pads),
        "pad_min_V": min(float(p.min()) for p in pads),
        "pilot_uA": 1e6 * trace.integral(trace.i("vos"), a, b) / (b - a),
        "star_V": float(trace.at(trace.v("star") - trace.v("pgnd"), b)),
    }


def summarize(net, trace, case, meta, coil, skip=8):
    period = 1 / case.freq_hz
    drops = launch_release(trace, case)
    out = {
        "tag": case.tag,
        "case": case.record(),
        "meta": meta,
        "coil": coil.record() if coil else None,
        "release_s": drops,
    }
    begin = case.enable_s if case.launch == "oneshot" else case.ramp_s
    out["startup"] = stress(trace, case, begin, begin + 2 * period)
    swing = [
        float(np.ptp(trace.v(f"d_ck{k}")[trace.t > trace.t[-1] - 2 * period]))
        for k in range(4)
    ]
    out.update(
        final_swing_V=swing,
        launch_pulse=drops["init"] is not None and drops["ld"] is not None,
    )
    out["idle"] = idle_state(trace, case)
    release = drops["init"] - 5e-9 if out["launch_pulse"] else case.ramp_s
    up, down = phase_edges(trace, case, release)
    rows = cycle_table(up, down, period)
    used = rows[skip:]
    out["stability"] = stability(net, trace, case, used, up)
    out["rotation"] = rotation(rows)
    out["cycles_seen"] = len(rows)
    out["started"] = min(swing) > 0.6 * case.vdd
    if len(used) < 3 or not all(np.isfinite(r["peak"]) for r in used):
        out["steady"] = stress(trace, case, trace.t[-1] - 4 * period, trace.t[-1])
        out["slips"] = sum(not r["clean"] for r in rows)
        return judge(out, launch=out["launch_pulse"], window=False)
    a, b = used[0]["start"], used[-1]["stop"]
    freq = len(used) / (b - a)
    gaps = np.array([r["gaps"] for r in used])
    out.update(
        freq_MHz=freq * 1e-6,
        slips=sum(not r["clean"] for r in used),
        window_us=[a * 1e6, b * 1e6],
        window_cycles=len(used),
    )
    out.update(gap_min_deg=float(np.nanmin(gaps)), gap_max_deg=float(np.nanmax(gaps)))
    out["phase_error_deg"] = phase_error(
        trace, [f"d_ck{k}" for k in range(4)], freq, a, b
    )
    out["logic"] = words(
        trace, [r["peak"] for r in used], case.vdd, stimulus=case.stimulus
    )
    out["steady"] = stress(trace, case, a, b)
    compared = used[:ENERGY_CYCLES]
    out["energy"] = energy(
        net, trace, compared[0]["start"], compared[-1]["stop"], len(compared), case
    )
    last = used[-LATE_CYCLES:]
    c, d = last[0]["start"], last[-1]["stop"]
    out["late"] = {
        "freq_MHz": len(last) / (d - c) * 1e-6,
        "phase_error_deg": phase_error(
            trace, [f"d_ck{k}" for k in range(4)], len(last) / (d - c), c, d
        ),
    }
    out["late"]["energy"] = energy(net, trace, c, d, len(last), case)["E_bat_fJ"]
    out["star_V"] = [
        float(trace.at(trace.v("star") - trace.v("pgnd"), x))
        for x in (case.enable_s, a, b)
    ]
    drift = (out["star_V"][2] - out["star_V"][1]) / (b - a)
    out["star_net_uA"] = 9.4e-9 * drift * 1e6
    return judge(
        out,
        launch=out["launch_pulse"],
        edges=not out["slips"],
        logic=not out["logic"]["word_errors"] and not out["logic"]["bad_rails"],
        energy=closes(out["energy"]),
    )
