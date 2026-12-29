import numpy as np

from .energy import closes, residual_pct
from .engine import ledger

ENDURANCE_CYCLES = 100
LATE_CYCLES = 6
AMPLITUDE_LIMIT_PCT = 2.0
DRAIN_LIMIT_PCT = 1.0


def retention(trace, rows, vdd):
    width = min(LATE_CYCLES, len(rows) // 2)
    extrema = []
    for k in range(4):
        wave = trace.v(f"d_ck{k}")
        cycles = [trace.window(wave, row["start"], row["stop"]) for row in rows]
        extrema.append([(np.max(c), np.min(c)) for c in cycles])
    volts = np.array(extrema)
    early = volts[:, :width].mean(axis=1)
    late = volts[:, -width:].mean(axis=1)
    polarity = np.array([1.0, -1.0])
    initial = (early - vdd / 2) * polarity
    remaining = (volts[:, width:] - vdd / 2) * polarity
    if not np.all(initial > 0):
        return {
            "crest_droop_pct": None,
            "trough_droop_pct": None,
            "crest_rise_pct": None,
            "trough_rise_pct": None,
        }
    change = 100 * (remaining - initial[:, None]) / initial[:, None]
    droop = np.maximum(0, -change.min(axis=(0, 1)))
    rise = np.maximum(0, change.max(axis=(0, 1)))
    return {
        "window_cycles": width,
        "early_crest_V": early[:, 0].tolist(),
        "early_trough_V": early[:, 1].tolist(),
        "late_crest_V": late[:, 0].tolist(),
        "late_trough_V": late[:, 1].tolist(),
        "crest_droop_pct": float(droop[0]),
        "trough_droop_pct": float(droop[1]),
        "crest_rise_pct": float(rise[0]),
        "trough_rise_pct": float(rise[1]),
    }


def tank_balance(net, trace, rows):
    book = ledger(net, trace, rows[0]["start"], rows[-1]["stop"])
    delta, dissipated = book["tank_delta_J"], book["dissipated_J"]
    drain = None
    if delta is not None and np.isfinite(dissipated) and dissipated > 0:
        drain = float(100 * abs(delta) / dissipated)
    return {
        "tank_delta_J": delta,
        "dissipated_J": dissipated,
        "tank_drain_pct": drain,
        "residual_pct": book["residual_pct"],
        "residual_bat_pct": residual_pct(book, book["source_J"].get("battery", 0.0)),
    }


def within(value, limit):
    return bool(
        value is not None
        and np.isfinite(value)
        and np.isfinite(limit)
        and 0 <= value <= limit
    )


def stability(net, trace, case, rows, up):
    minimum = max(case.min_cycles, ENDURANCE_CYCLES if case.endurance_required else 3)
    period = 1 / case.freq_hz
    stop = case.enable_s + case.cycles * period
    checks = {
        "min_cycles": len(rows) >= minimum,
        "trace_complete": bool(trace.t[-1] >= stop - 1e-6 * period),
        "oscillation": all(
            len(edges) > 0 and trace.t[-1] - edges[-1] < 1.35 * period for edges in up
        ),
        "phase_slips": all(r["clean"] and np.isfinite(r["peak"]) for r in rows),
    }
    result = {"cycles": len(rows), "min_cycles": minimum, "checks": checks}
    if len(rows) < 3:
        return result
    result.update(retention(trace, rows, case.vdd))
    result.update(tank_balance(net, trace, rows))
    gaps = np.array([r["gaps"] for r in rows])
    offsets = np.cumsum(gaps, axis=1) - np.arange(1, 5) * 90
    result["quad_err_deg"] = float(np.max(np.abs([gaps - 90, offsets])))
    checks.update(
        crest_droop=within(result["crest_droop_pct"], AMPLITUDE_LIMIT_PCT),
        trough_droop=within(result["trough_droop_pct"], AMPLITUDE_LIMIT_PCT),
        crest_rise=within(result["crest_rise_pct"], AMPLITUDE_LIMIT_PCT),
        trough_rise=within(result["trough_rise_pct"], AMPLITUDE_LIMIT_PCT),
        tank_drain=within(result["tank_drain_pct"], DRAIN_LIMIT_PCT),
        steady_energy=closes(result),
    )
    if case.stimulus == "all_zero" or case.endurance_required:
        checks["quadrature"] = within(result["quad_err_deg"], case.quad_limit_deg)
    return result
