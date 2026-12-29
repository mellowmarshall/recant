import argparse
from collections import Counter
from dataclasses import replace
import json
from math import isclose
from pathlib import Path
from random import Random
from tempfile import TemporaryDirectory

from circuit import baseline, Gate
from evaluator import evaluate
from oracle import CELL, load_oracle
from r4lal import MAX_RESIDUAL_PCT, WIRE_FF
from rewrite import fold
from search import decode
from spice import vectors
from verify import exhaustive, miter


def reject(function, *args):
    try:
        function(*args)
    except ValueError:
        return
    raise AssertionError(function.__name__)


def check_calibration(directory):
    frame = json.loads((directory / "oracle.json").read_text())
    reference = json.loads((directory / "base-relu.json").read_text())
    symbol = next(c for c in frame["cells"] if c["name"] == CELL)
    with TemporaryDirectory(dir=directory) as tmp:
        path = Path(tmp) / "invalid.json"
        for key, value in [("status", "FAIL"), ("verified", False)]:
            path.write_text(json.dumps(frame | {key: value}))
            reject(load_oracle, path, reference)
        for key, value in [
            ("status", "FAIL"),
            ("verified", False),
            ("e_adiab_j", symbol["e_adiab_j"] * 2),
            ("r_on_ohm", 1e20),
            ("r_on_ohm", 1e-30),
            ("c_eff_f", 1.0),
            ("c_eff_f", 1e-30),
            ("ledger_residual_pct", 0.08),
            ("e_nonadiab_j", float("nan")),
        ]:
            cell = symbol | {key: value}
            path.write_text(json.dumps(frame | {"cells": [cell]}))
            reject(load_oracle, path, reference)
        for changes in [
            dict(r_on_ohm=2 * symbol["r_on_ohm"], e_adiab_j=2 * symbol["e_adiab_j"]),
            dict(c_eff_f=2 * symbol["c_eff_f"], r_on_ohm=symbol["r_on_ohm"] / 4),
            dict(e_nonadiab_j=0),
        ]:
            path.write_text(json.dumps(frame | {"cells": [symbol | changes]}))
            reject(load_oracle, path, reference)


def check_folds():
    c = baseline("clamp", 8)
    row = c.gates
    rng = Random(83)
    for _ in range(6):
        edited = fold(row, c.inputs, rng)
        if sum(a != b for a, b in zip(row, edited, strict=True)) != 2:
            raise AssertionError("fold must change one complementary pair")
        miter(c.kind, c.n, c.wires, 0, edited)
        row = edited
    if replace(c, gates=row).counts()["toffoli"] != 8:
        raise AssertionError("six atomic folds must eliminate six CCX gates")


def check_summary(directory):
    summary = json.loads((directory / "summary.json").read_text())
    limits = summary["limitations"]
    for name in ("mac8", "mac2", "trap_fj", "clamp8"):
        if not limits.get(name):
            raise AssertionError(f"missing limitation for {name}")
    measurements = summary["physical"]
    clamp = limits["clamp8"]
    variance = [measurements["clamp8_" + k]["variance_ff2"] for k in ("raw", "best")]
    proxy = summary["search"]["clamp8"]["designs"]
    opposite = (variance[1] - variance[0]) * (
        proxy["best"]["variance_ff2"] - proxy["baseline"]["variance_ff2"]
    ) < 0
    if (
        not clamp["proxy"]
        or not clamp["guidance"]
        or clamp["live_variance_ff2"] != variance
        or clamp["opposite_variance_direction"] != opposite
    ):
        raise AssertionError("incorrect Clamp limitations")
    for name in ("relu8_raw", "clamp8_raw", "mac2_raw", "mac2_scheduled"):
        before = measurements[name]
        after = measurements[name.split("_")[0] + "_best"]
        for row in (before, after):
            if row["vectors"] != 16 or not 0 <= row["residual_pct"] <= MAX_RESIDUAL_PCT:
                raise AssertionError(name)
        for key in ("energy_fj", "trap_fj", "variance_ff2"):
            delta = summary["best_vs_baseline_pct"][name][key]
            if before[key] and not isclose(
                delta, 100 * (after[key] - before[key]) / before[key], abs_tol=1e-10
            ):
                raise AssertionError((name, key))
    if clamp["live_change_pct"] != summary["best_vs_baseline_pct"]["clamp8_raw"]:
        raise AssertionError("inconsistent Clamp changes")


def check_schedule(directory, record):
    raw, scheduled = (
        decode(record[k]).compile("mac", 2) for k in ("baseline", "scheduled")
    )
    if raw != baseline("mac", 2) or Counter(raw.gates) != Counter(scheduled.gates):
        raise AssertionError("scheduled baseline must retain all 13 gates")
    certificate = record["scheduled"]["certificate"]
    if certificate["states"] != 64 or certificate["garbage_bits"]:
        raise AssertionError("uncertified schedule")
    for name, key in (
        ("base-mac2_raw", "baseline"),
        ("base-mac2_scheduled", "scheduled"),
        ("evolved-mac", "best"),
    ):
        report = json.loads((directory / (name + ".json")).read_text())
        if report["stages"] != record[key]["metrics"]["stages"]:
            raise AssertionError("MAC schedule differs from measured design")
        if [tuple(row["input"]) for row in report["traces"]] != vectors("mac"):
            raise AssertionError("MAC vector mismatch")
    if (
        record["scheduled"]["metrics"]["stages"]
        >= record["baseline"]["metrics"]["stages"]
    ):
        raise AssertionError("baseline scheduling did not reduce stages")


def check_archive(directory):
    for tag in ("relu8", "clamp8", "mac2", "mac8"):
        path = directory / (tag + ".json")
        record = json.loads(path.read_text())
        controls = [(t["seed"], t["budget"]) for t in record["trials"] if t["random"]]
        trials = [(t["seed"], t["budget"]) for t in record["trials"] if not t["random"]]
        if not trials or trials != controls:
            raise AssertionError("unpaired search budgets")
        if tag == "mac2":
            check_schedule(directory, record)
        metrics = evaluate(path)
        wanted = record["best"]["metrics"]
        if metrics["combined_score"] != -wanted["J_fj"] or any(
            metrics[k] != wanted[k] for k in wanted if k != "phases_ff2"
        ):
            raise AssertionError(tag)
        if tag == "relu8":
            fan = (load_oracle(directory / "oracle.json").cap - WIRE_FF) / 4
            variance = (2 * 7 * fan) ** 2 / 4
            if not isclose(variance, record["baseline"]["metrics"]["phases_ff2"][1]):
                raise AssertionError("lost common sign covariance")
        print(tag, "re-evaluated", metrics["combined_score"])


def check_garbage():
    c = baseline("clamp", 8)
    dirty = replace(c, gates=c.gates + (Gate("X", (c.wires,)),))
    if exhaustive(dirty)["dirty_ancilla"] != [1]:
        raise AssertionError("dirty work bit missed")
    reject(miter, c.kind, c.n, dirty.wires, 0, dirty.gates)
    broken = replace(c, gates=c.gates + (Gate("X", (c.inputs,)),))
    reject(exhaustive, broken)
    reject(miter, c.kind, c.n, c.wires, 0, c.gates[1:])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    directory = parser.parse_args().directory
    check_summary(directory)
    check_folds()
    check_calibration(directory)
    check_archive(directory)
    check_garbage()
