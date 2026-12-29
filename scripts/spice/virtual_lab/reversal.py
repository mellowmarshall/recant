import numpy as np

from .energy import judge
from .measure import cycle_table, launch_release, phase_edges, stress, words
from .silicon import decode, rail_errors

GUARD = 0.2
RAIL_LIMIT = 0.12


def sample(trace, when):
    def at(node):
        return float(trace.at(trace.v(node), when))

    return at


def measure_return(trace, peaks, when, vdd, period):
    peaks = np.asarray(peaks, dtype=float)
    known = np.flatnonzero(np.isfinite(peaks))
    before = [int(i) for i in known if peaks[i] < when - GUARD * period]
    after = [int(i) for i in known if peaks[i] > when + GUARD * period]
    out = {
        "forward_steps": 0,
        "reverse_steps": 0,
        "home_words": None,
        "return_words": None,
        "return_us": None,
        "return_worst_rail_mV": None,
        "returned_home": False,
    }
    if not before or not after:
        return {**out, "return_note": "no sample on both sides of the reversal"}
    turn = int(known[np.argmin(np.abs(peaks[known] - when))])
    start = before[0]
    out["forward_steps"], out["reverse_steps"] = turn - start, after[-1] - turn
    at_home = sample(trace, peaks[start])
    home = decode(at_home)
    out["home_words"] = [list(w) for w in home]
    target = 2 * turn - start
    if out["forward_steps"] < 1 or target not in after:
        return {**out, "return_note": f"no sample at reverse step {turn - start}"}
    at_end = sample(trace, peaks[target])
    end = decode(at_end)
    worst = max(rail_errors(at_end, vdd))
    clean = max(worst, max(rail_errors(at_home, vdd))) < RAIL_LIMIT * vdd
    out.update(
        return_words=[list(w) for w in end],
        return_us=1e6 * float(peaks[target]),
        return_worst_rail_mV=1e3 * worst,
        returned_home=bool(clean and end == home),
        return_note="measured",
    )
    return out


def direction(trace, case, out):
    level, period = case.vdd / 2, 1 / case.freq_hz
    drops = launch_release(trace, case)
    flips = trace.crossings(trace.v("gate"), level, True, case.enable_s)
    out["direction"] = {"gate_events": len(flips), "returned_home": False}
    if drops["init"] is None or len(flips) != 1:
        return judge(out, returned=False)
    when = float(flips[0])
    up, down = phase_edges(trace, case, drops["init"] - 5e-9)
    rows = cycle_table(up, down, period)
    peaks = np.array([r["peak"] for r in rows])
    home = measure_return(trace, peaks, when, case.vdd, period)
    known = np.flatnonzero(np.isfinite(peaks))
    turn = int(known[np.argmin(np.abs(peaks[known] - when))])
    first = (
        words(trace, peaks[known[:1]], case.vdd, stimulus=case.stimulus)["first"] or 0
    )
    keep = [int(i) for i in known if abs(peaks[i] - when) > GUARD * period]
    path = [first + i if i <= turn else first + 2 * turn - i for i in keep]
    out["logic"] = {
        **words(trace, peaks[keep], case.vdd, path, stimulus=case.stimulus),
        "first": first,
    }
    out["direction"].update(
        home,
        gate_us=when * 1e6,
        request_to_gate_ns=1e9 * (when - case.reverse_s),
        split_mV=1e3 * float(trace.at(trace.v("d_ck1") - trace.v("d_ck3"), when)),
        s0_ratio=float(trace.at(trace.v("d_ck0"), when)) / case.vdd,
        stress=stress(trace, case, when - 0.1 * period, when + 0.1 * period),
    )
    out["slips"] = sum(not r["clean"] for r in rows[2:])
    return judge(
        out,
        edges=not out["slips"],
        logic=not out["logic"]["word_errors"] and not out["logic"]["bad_rails"],
        returned=home["returned_home"],
    )
