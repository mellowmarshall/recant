import argparse
import json
from dataclasses import replace
from math import pi, sqrt
from pathlib import Path

import numpy as np

from .benches import BENCHES
from .coils import DESIGNS, TARGET_HZ, from_em3d, verified_ids
from .engine import Paths, Trace
from .measure import summarize
from .metrology import analyse_drive
from .reversal import direction
from .schedule import clean, load, run_all
from .silicon import load_core
from .twin import Case, prepare, simulate

BIAS = {
    "TT": {"vdd": 1.80, "pump": 8},
    "SS": {"vdd": 1.90, "pump": 16},
    "FF": {"vdd": 1.60, "pump": 10},
}
DIR_BIAS = {"vdd": 1.90, "pump": 13, "release": 2, "crossbar": True}
FIXED = {"park": True, "star_drive_ohm": 10.0, "star_release_s": 1.0e-6}
AS_DRAWN = {"park": False, "star_drive_ohm": 0.0, "star_release_s": 0.0}
LOAD_DELAY_S = 0.254e-6
CAL_CHECKS = ("calibration", "logic", "energy")


def aligned_enable(freq, ramp_s=5.0e-6):
    period = 1 / freq
    target = 0.06 * period - LOAD_DELAY_S
    return (np.ceil((ramp_s + 1e-6 - target) / period)) * period + target


def calibration(corner, extra, tag):
    return Case(
        f"cal_{tag}_{corner}",
        corner=corner,
        tank="none",
        drive=True,
        shunt_ohm=0.1,
        cycles=8,
        enable_s=float(aligned_enable(TARGET_HZ)),
        **{"drive_ohm": 20.0, **extra},
    )


def tuned(paths, corner, tag):
    result = load(paths, f"cal_{tag}_{corner}") or {}
    verdicts = result.get("verdicts", {})
    checks = {
        "passed": result.get("passed"),
        **{k: verdicts.get(k) for k in CAL_CHECKS},
    }
    failed = [name for name, ok in checks.items() if ok is not True]
    if failed:
        raise SystemExit(f"no valid calibration for {tag} {corner}: {failed}")
    load_pf = [p["C_pF"] for p in result["ports"]]
    return tuple(round(max(load_pf) - c, 3) for c in load_pf), max(load_pf)


def spare_pf(coil, load_pf):
    return 1e12 / ((2 * pi * TARGET_HZ) ** 2 * coil.l_h) - coil.cp_f * 1e12 - load_pf


def coil_for(kind, load_pf):
    design, base = DESIGNS[kind]
    best = None
    for turns in range(int(base * 0.5), int(base * 2.5)):
        coil = design(27, float(turns))
        spare = spare_pf(coil, load_pf)
        if spare >= 0:
            best = (coil.l_h, spare)
    if best is None:
        raise SystemExit("no coil fits the load")
    return best


def em3d_case(paths, corner, record, coil_id):
    coil = from_em3d(record, 27, coil_id)
    case = autonomous(paths, corner, "em3d", coil_json=record, coil_id=coil_id)
    balance, peak = tuned(paths, corner, "std")
    worst = max(tuned(paths, c, "std")[1] for c in BIAS)
    pad = max(0.0, spare_pf(coil, worst)) + worst - peak
    farad = coil.cp_f + (peak + pad) * 1e-12
    return replace(
        case,
        tag=f"em3d_{coil_id}_{corner}",
        coil_h=coil.l_h,
        freq_hz=round(1 / (2 * pi * sqrt(coil.l_h * farad)), -2),
        board_trim_pf=tuple(round(b + pad, 3) for b in balance),
    )


def autonomous(paths, corner, tag, bias=None, group="std", kind="rm8", **extra):
    balance, peak = tuned(paths, corner, group)
    worst = max(tuned(paths, c, group)[1] for c in BIAS)
    henry, pad = coil_for(kind, worst)
    pad += worst - peak
    base = Case(
        f"{tag}_{corner}",
        corner=corner,
        coil=kind,
        coil_h=henry,
        **{**(bias or BIAS[corner]), **FIXED, **extra},
    )
    return replace(base, board_trim_pf=tuple(round(b + pad, 3) for b in balance))


def pair_mode(paths, corner, tag, **extra):
    case = autonomous(paths, corner, tag, **extra)
    henry = case.coil_h / (1 + case.coupling)
    spare = [t - 2 * case.interwinding_pf for t in case.board_trim_pf]
    shift = min(0.0, min(spare))
    return replace(
        case,
        tank="pair",
        coil_h=henry,
        board_trim_pf=tuple(round(max(0.0, s - shift), 3) for s in spare),
    )


def drive_case(corner, freq, **extra):
    return Case(
        f"ext_{corner}_{int(freq / 1e3)}k",
        corner=corner,
        tank="none",
        drive=True,
        jumper=False,
        freq_hz=freq,
        cycles=17,
        enable_s=float(aligned_enable(freq)),
        **{**BIAS[corner], **extra},
    )


def tracer(paths, core):
    def fetch(case):
        deck = prepare(case, paths, core)
        store, key = paths.out / "traces" / f"{case.tag}.npz", deck.key()
        if store.exists():
            with np.load(store) as saved:
                if str(saved["input_sha256"]) == key:
                    data = {k[2:]: saved[k] for k in saved.files if k.startswith("s_")}
                    return deck, Trace(data), json.loads(str(saved["meta"]))
        trace, meta = simulate(case, paths, deck)
        store.parent.mkdir(exist_ok=True)
        waves = {f"s_{name}": wave for name, wave in trace.data.items()}
        np.savez_compressed(store, input_sha256=key, meta=json.dumps(meta), **waves)
        return deck, trace, meta

    return fetch


def worker(paths, core):
    fetch = tracer(paths, core)

    def run(case):
        deck, trace, meta = fetch(case)
        if case.drive:
            return analyse_drive(deck.net, trace, case, meta)
        out = summarize(deck.net, trace, case, meta, deck.coil)
        return direction(trace, case, out) if case.reverse_s < 1e-3 else out

    return run


def show(name, results):
    summary = {
        "suite": name,
        "cases": len(results),
        "passed": sum(bool(r.get("passed")) for r in results),
        "endurance_verified": sum(bool(r.get("endurance_verified")) for r in results),
        "no_result": [r["tag"] for r in results if "error" in r],
    }
    print(json.dumps(summary), flush=True)


def main():
    from .suites import SUITES

    parser = argparse.ArgumentParser()
    Paths.add_arguments(parser)
    parser.add_argument("--limit", type=int, default=2)
    parser.add_argument("--coil-json", type=Path)
    parser.add_argument("--coil-id", action="append")
    parser.add_argument("--only", action="append")
    parser.add_argument("suites", nargs="+", choices=[*SUITES, "em3d", *BENCHES])
    args = parser.parse_args()
    if not args.coil_json and "em3d" in args.suites:
        parser.error("em3d needs --coil-json")
    paths = Paths.from_args(args)
    core = load_core(paths.artifacts)
    for name in args.suites:
        if name in BENCHES:
            rows = BENCHES[name](paths, args)
            (paths.out / f"{name}.json").write_text(json.dumps(clean(rows), indent=1))
            print(json.dumps({"bench": name, "rows": len(rows)}), flush=True)
            continue
        if name == "em3d":
            names = args.coil_id or verified_ids(args.coil_json)
            cases = [
                em3d_case(paths, c, args.coil_json, i) for i in names for c in BIAS
            ]
        else:
            cases = SUITES[name](paths)
        cases = [c for c in cases if not args.only or c.tag in args.only]
        results = run_all(
            paths,
            cases,
            lambda case: prepare(case, paths, core).key(),
            worker(paths, core),
            args.limit,
        )
        show(name, list(results.values()))


if __name__ == "__main__":
    main()
