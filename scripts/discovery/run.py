import argparse
import json
from pathlib import Path
import shutil
import subprocess

from bench import baselines, benchmark, summary
from oracle import calibration, load_oracle
from proof import build
from r4lal import toolchain
from search import METHOD, decode, discover
from spice import simulate
from verify import certify


def save(path, data):
    path.write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


def telemetry():
    for command in (["uptime"], ["free", "-h"]):
        subprocess.run(command, check=True)


def run(args):
    print(METHOD, flush=True)
    out = args.output.resolve()
    out.mkdir(parents=True)
    tools = args.tools.resolve()
    _, pdk = toolchain(tools)
    raw = args.replay.resolve() if args.replay else out
    candidates = {}
    sizes = {"relu": 8, "clamp": 8, "mac": 2}
    circuits = baselines()
    if not args.replay:
        telemetry()
        simulate(tools, raw / "base", circuits)
    initial = circuits.pop("relu")
    reference = benchmark(pdk, raw / "base/relu", initial)
    save(out / "base-relu.json", reference)
    cal = out / "oracle.json"
    if args.asta:
        shutil.copyfile(args.asta, cal)
    else:
        save(cal, calibration(reference["traces"][0], initial.wires))
    oracle = load_oracle(cal)
    telemetry()
    results = []
    for kind, n in [*sizes.items(), ("mac", 8)]:
        result = discover(kind, n, oracle, args.budget, args.seeds)
        for key in result["designs"]:
            g = decode(result[key])
            circuit = g.compile(kind, n)
            result[key]["certificate"] = certify(circuit, g.rows)
            if key == "best" and n == sizes[kind]:
                candidates[kind] = circuit
            print(kind, n, key, result[key]["metrics"], flush=True)
        save(out / f"{kind}{n}.json", result)
        results.append(result)
    if not args.replay:
        telemetry()
        simulate(tools, raw / "evolved", candidates)
    physical = {"relu8_raw": reference}
    for label, collection in [("base", circuits), ("evolved", candidates)]:
        for kind, circuit in collection.items():
            metrics = benchmark(pdk, raw / label / kind, circuit)
            save(out / f"{label}-{kind}.json", metrics)
            suffix = "best" if label == "evolved" else "raw"
            if kind == "mac2_scheduled":
                suffix = "scheduled"
            physical[f"{circuit.kind}{circuit.n}_{suffix}"] = metrics
    axioms = build(out / "lean", results)
    save(out / "axioms.json", axioms)
    report = summary(results, physical, axioms)
    save(out / "summary.json", report)
    print(json.dumps(report["best_vs_baseline_pct"], indent=2), flush=True)
    telemetry()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=METHOD)
    parser.add_argument("--tools", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--replay",
        type=Path,
        help="Verify matching unfolded decks and remeasure their raw waveforms.",
    )
    parser.add_argument(
        "--asta",
        type=Path,
        help="Check external ASTA symbol data against the held-out GF180 ReLU transients.",
    )
    parser.add_argument(
        "--budget",
        type=int,
        default=240,
        help="Edit attempts per seed for each of MAP-Elites and the random walk.",
    )
    parser.add_argument("--seeds", type=int, nargs="+", default=[83, 149, 317])
    run(parser.parse_args())
