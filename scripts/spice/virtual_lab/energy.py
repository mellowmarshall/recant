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
    worst = max(book["residual_pct"], book["residual_bat_pct"])
    return bool(worst <= LEDGER_LIMIT_PCT)


def judge(result, **verdicts):
    result["verdicts"] = {**result.get("verdicts", {}), **verdicts}
    result["passed"] = all(result["verdicts"].values())
    return result
