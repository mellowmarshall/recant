import argparse
from dataclasses import replace
import json
from math import isclose
from pathlib import Path
from tempfile import TemporaryDirectory

from circuit import baseline, Gate
from evaluator import evaluate
from oracle import load_oracle
from r4lal import WIRE_FF
from verify import exhaustive, miter


def reject(function, *args):
    try:
        function(*args)
    except ValueError:
        return
    raise AssertionError(function.__name__)


def check_calibration(directory):
    frame = json.loads((directory / "oracle.json").read_text())
    with TemporaryDirectory(dir=directory) as tmp:
        path = Path(tmp) / "invalid.json"
        for key, value in [("status", "FAIL"), ("verified", False)]:
            path.write_text(json.dumps(frame | {key: value}))
            reject(load_oracle, path)
        for key, value in [
            ("status", "FAIL"),
            ("verified", False),
            ("e_adiab_j", frame["cells"][0]["e_adiab_j"] * 2),
            ("r_on_ohm", 1e20),
            ("r_on_ohm", 1e-30),
            ("c_eff_f", 1.0),
            ("c_eff_f", 1e-30),
            ("ledger_residual_pct", 0.1),
            ("e_nonadiab_j", float("nan")),
        ]:
            cell = frame["cells"][0] | {key: value}
            path.write_text(json.dumps(frame | {"cells": [cell]}))
            reject(load_oracle, path)


def check_archive(directory):
    for tag in ("relu8", "clamp8", "mac2", "mac8"):
        path = directory / (tag + ".json")
        record = json.loads(path.read_text())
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
    check_calibration(directory)
    check_archive(directory)
    check_garbage()
