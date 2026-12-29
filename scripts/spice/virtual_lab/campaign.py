import argparse
import json
from dataclasses import replace
from math import pi
from pathlib import Path

import numpy as np

from .coils import DESIGNS, from_em3d
from .engine import Paths
from .measure import summarize
from .metrology import analyse_drive, direction, latchup_sweep
from .schedule import load, run_all
from .silicon import load_core
from .twin import Case, simulate

BIAS = {
    "TT": {"vdd": 1.80, "pump": 8},
    "SS": {"vdd": 1.90, "pump": 16},
    "FF": {"vdd": 1.60, "pump": 10},
}
DIR_BIAS = {"vdd": 1.90, "pump": 13, "release": 2, "crossbar": True}
FIXED = {"park": True, "star_drive_ohm": 10.0, "star_release_s": 1.0e-6}
AS_DRAWN = {"park": False, "star_drive_ohm": 0.0, "star_release_s": 0.0}
TARGET_HZ = 1.0e6
LOAD_DELAY_S = 0.254e-6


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
        **{"drive_ohm": 1.0, **extra},
    )


def tuned(paths, corner, tag):
    result = load(paths, f"cal_{tag}_{corner}")
    if not result or "ports" not in result:
        raise SystemExit(f"run the calibration for {tag} {corner} first")
    load_pf = [p["C_pF"] for p in result["ports"]]
    return tuple(round(max(load_pf) - c, 3) for c in load_pf), max(load_pf)


def spare_pf(coil, load_pf):
    return 1e12 / ((2 * pi * TARGET_HZ) ** 2 * coil.l_h) - coil.cp_f * 1e12 - load_pf


def coil_for(kind, load_pf, record=None, coil_id=None):
    if record:
        coil = from_em3d(record, 27, coil_id)
        spare = spare_pf(coil, load_pf)
        if spare < 0:
            raise SystemExit(
                f"the em3d coil inductance is too high: remove {-spare:.1f} pF of load"
            )
        return coil.l_h, spare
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


def autonomous(paths, corner, tag, bias=None, group="std", kind="rm8", **extra):
    balance, peak = tuned(paths, corner, group)
    worst = max(tuned(paths, c, group)[1] for c in BIAS)
    henry, pad = coil_for(kind, worst, extra.get("coil_json"), extra.get("coil_id"))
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


def em3d_suite(paths, record, coil_id):
    if not record:
        raise SystemExit("--coil-json needs a recant.em3d_resonator.v1 record")
    return [
        autonomous(paths, c, "em3d", coil_json=record, coil_id=coil_id) for c in BIAS
    ]


def worker(paths, core):
    def run(case):
        net, trace, meta, coil = simulate(case, paths, core)
        names = [
            "star",
            "pgnd",
            "vdd",
            "d_tk0",
            "d_ck0",
            "d_ck1",
            "d_ck2",
            "d_ck3",
            "lf0",
            "lf1",
            "lf2",
            "lf3",
            "init",
            "ld",
        ]
        keep = {n: trace.v(n).astype("f4") for n in names}
        extra = [
            n
            for n in ("gate", "probe0", "probe0g", "d_obs", "b_obs")
            if n in trace.data
        ]
        np.savez_compressed(
            paths.out / f"{case.tag}.npz",
            time=trace.t,
            **keep,
            **{n: trace.v(n).astype("f4") for n in extra},
        )
        if case.drive:
            return analyse_drive(net, trace, case, meta)
        out = summarize(net, trace, case, meta, coil)
        if case.reverse_s < 1e-3:
            out = direction(net, trace, case, out)
        return out

    return run


def main():
    from .suites import SUITES

    parser = argparse.ArgumentParser()
    Paths.add_arguments(parser)
    parser.add_argument("--limit", type=int, default=3)
    parser.add_argument("--coil-json", type=Path)
    parser.add_argument("--coil-id")
    parser.add_argument("--only", action="append")
    parser.add_argument("suites", nargs="+", choices=[*SUITES, "em3d", "latchup"])
    args = parser.parse_args()
    paths = Paths.from_args(args)
    core = load_core(paths.artifacts)
    for name in args.suites:
        if name == "latchup":
            rows = [
                row
                for corner in BIAS
                for row in latchup_sweep(paths, Case("latchup", corner=corner))
            ]
            (paths.out / "latchup.json").write_text(json.dumps(rows, indent=1))
            print(
                json.dumps(
                    {
                        "suite": name,
                        "cases": len(rows),
                        "latched": sum(row["latched"] is True for row in rows),
                        "no_result": sum(row["latched"] is None for row in rows),
                    }
                ),
                flush=True,
            )
            continue
        cases = (
            em3d_suite(paths, args.coil_json, args.coil_id)
            if name == "em3d"
            else SUITES[name](paths)
        )
        cases = [c for c in cases if not args.only or c.tag in args.only]
        results = run_all(paths, cases, worker(paths, core), args.limit)
        failed = [t for t, r in results.items() if "error" in r]
        print(
            json.dumps(
                {
                    "suite": name,
                    "cases": len(results),
                    "passed": sum(bool(r.get("passed")) for r in results.values()),
                    "run_errors": failed,
                }
            ),
            flush=True,
        )


if __name__ == "__main__":
    main()
