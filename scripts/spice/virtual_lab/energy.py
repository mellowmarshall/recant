from math import isfinite

from .engine import ledger
from .silicon import SLOTS_PER_ROW

SUPPLIES = {"vcore": 1, "vpil": 29}
LEDGER_LIMIT_PCT = 0.1


def energy(net, trace, a, b, cycles, case):
    book = ledger(net, trace, a, b)
    scale = 1e15 / (cycles * case.rows * SLOTS_PER_ROW)
    out = {
        f"{kind}_{name}_fJ": value * scale
        for kind in ("source", "loss", "stored", "ports")
        for name, value in book[f"{kind}_J"].items()
    }
    battery = book["source_J"].get("battery", 0.0)
    out["E_bat_fJ"] = battery * scale
    out["E_io_fJ"] = book["source_J"].get("io_supply", 0.0) * scale
    out["E_total_fJ"] = book["supplied_J"] * scale
    out["io_uA"] = -1e6 * trace.integral(trace.i("vio"), a, b) / (b - a)
    out["residual_pct"] = book["residual_pct"]
    out["residual_bat_pct"] = residual_pct(book, battery)
    for rail, pin in SUPPLIES.items():
        volts = trace.v(f"b_{rail}") - trace.v("pgnd")
        out[f"rail_{rail}_fJ"] = trace.work(volts, trace.i(f"lw{pin}"), a, b) * scale
    return out


def residual_pct(book, reference):
    return 100.0 * abs(book["supplied_J"] - book["used_J"]) / max(abs(reference), 1e-30)


def closes(book):
    return all(
        isfinite(value) and 0 <= value <= LEDGER_LIMIT_PCT
        for value in (book["residual_pct"], book["residual_bat_pct"])
    )


def judge(result, **verdicts):
    case = result.get("case", {})
    required = case.get("endurance_required", False)
    gate = required or case.get("stimulus") == "all_zero"
    if gate or "stability" in result:
        stability = result.get("stability", {})
        cycles = stability.get("cycles", 0)
        logic = result.get("logic", {})
        checks = {
            **(stability.get("checks") or {"window": False}),
            "words": 0 < cycles <= logic.get("words", 0)
            and logic.get("word_errors") == 0,
            "rails": logic.get("rail_checks", 0) > 0 and logic.get("bad_rails") == 0,
        }
        result["stability_failures"] = [name for name, ok in checks.items() if not ok]
        result["tank_stable"] = all(checks.values())
        if gate:
            verdicts["tank_stable"] = result["tank_stable"]
    result["verdicts"] = {**result.get("verdicts", {}), **verdicts}
    result["passed"] = all(result["verdicts"].values())
    result["endurance_verified"] = required and result["passed"]
    return result
