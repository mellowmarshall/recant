import argparse
import json
from pathlib import Path
import shutil
import subprocess

from bench import benchmark
from circuit import baseline
from measure import measure
from oracle import calibration, load_oracle
from proof import build
from r4lal import toolchain
from search import decode, discover
from spice import simulate, vectors
from verify import certify


def save(path, data):
    path.write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


def telemetry():
    for command in (["uptime"], ["free", "-h"]):
        subprocess.run(command, check=True)


def run(args):
    out = args.output.resolve()
    out.mkdir(parents=True)
    tools = args.tools.resolve()
    _, pdk = toolchain(tools)
    raw = args.replay.resolve() if args.replay else out
    candidates = {}
    sizes = {"relu": 8, "clamp": 8, "mac": 2}
    circuits = {k: baseline(k, n) for k, n in sizes.items()}
    if not args.replay:
        telemetry()
        simulate(tools, raw / "base", circuits)
    initial = circuits["relu"]
    trace = measure(raw / "base/relu/0", initial, vectors("relu")[0], pdk, True)
    cal = out / "oracle.json"
    if args.asta:
        shutil.copyfile(args.asta, cal)
    else:
        save(cal, calibration(trace, initial.wires))
    oracle = load_oracle(cal)
    telemetry()
    results = []
    for kind, n in [*sizes.items(), ("mac", 8)]:
        result = discover(kind, n, oracle, args.budget, args.seeds)
        for key in ("baseline", "best"):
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
    for label, collection in [("base", circuits), ("evolved", candidates)]:
        for kind, circuit in collection.items():
            metrics = benchmark(pdk, raw / label / kind, circuit)
            save(out / f"{label}-{kind}.json", metrics)
            print(
                label,
                kind,
                {k: v for k, v in metrics.items() if k != "traces"},
                flush=True,
            )
    save(out / "axioms.json", build(out / "lean", results))
    telemetry()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--tools", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--replay", type=Path)
    parser.add_argument("--asta", type=Path)
    parser.add_argument("--budget", type=int, default=240)
    parser.add_argument("--seeds", type=int, nargs="+", default=[83, 149, 317])
    run(parser.parse_args())
