import argparse
import csv
import json
from dataclasses import asdict
from pathlib import Path

from .energy import PRICE_BASIS, compare, sweep
from .fixed import fixed_bench
from .photonic import Receiver, noise_report, quantize, samples, simulate
from .proof import metrics, prove
from .rank48 import FACTORS, PLINOPT_DATA
from .search import candidates, pareto
from .short_schedule import PLINOPT_SCHEDULE


def benchmark(n, trials, seed, receiver):
    source = list(samples(n, trials, seed))
    targets = [c for a, b, c in source]
    inputs = {
        bits: [(quantize(a, bits), quantize(b, bits)) for a, b, c in source]
        for bits in (8, 16)
    }
    rows = []
    for name, tile in candidates(n):
        checked, residual = prove(tile)
        if checked != n**6 or residual:
            raise ArithmeticError(
                f"{name} failed exact verification ({checked}, {residual})"
            )
        fixed = {
            bits: fixed_bench(tile, bits, cases, targets)
            for bits, cases in inputs.items()
        }
        rows.append(
            {
                "scheme": name,
                "entries_checked": checked,
                "max_rational_residual": str(residual),
                **metrics(tile),
                "fixed": fixed,
                "energy": sweep(tile, fixed),
                "mzi": {
                    (bits, sigma): simulate(
                        tile, cases, targets, bits, sigma, seed + 1, receiver
                    )
                    for bits, cases in inputs.items()
                    for sigma in (1e-3, 1e-2)
                },
            }
        )
    noise_report(rows)
    compare(rows)
    pareto(rows)
    return rows


def csv_rows(report):
    for n, rows in report["tiles"].items():
        for row in rows:
            common = {
                k: v
                for k, v in row.items()
                if k not in ("energy", "mzi", "fixed", "first_win_bits")
            }
            thresholds = {
                f"first_win_bits_vs_{key}": value
                for key, value in row["first_win_bits"].items()
            }
            for bits, cost in row["energy"].items():
                record = {"n": n, "input_bits": bits, **common, **thresholds, **cost}
                for k, v in row["fixed"].get(bits, {}).items():
                    if k != "operand_bits":
                        record[k] = v
                for m in row["mzi"]:
                    if m["input_bits"] == bits:
                        for k, v in m.items():
                            if k not in ("sigma", "input_bits"):
                                record[f"mzi_{m['sigma']}_{k}"] = v
                yield record


def write_csv(path, report):
    rows = csv_rows(report)
    first = next(rows)
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(first))
        writer.writeheader()
        writer.writerow(first)
        writer.writerows(rows)


def main():
    parser = argparse.ArgumentParser(
        description="Prove dyadic tile circuits and print CPU simulation results as JSON.",
        epilog="The polynomial kernel averages (A0+x A1)(B0+x B1) at x=±1 to recover the constant term modulo x²−1. Composition repeats this packing for block indices. PLinOpt coefficients and schedules are credited in scripts/packings/NOTICE (CeCILL-B 1.0).",
    )
    parser.add_argument("--size", type=int, choices=(4, 8), help="default runs both")
    parser.add_argument(
        "--trials",
        type=int,
        default=512,
        help="Monte Carlo trials per configuration (default 512)",
    )
    parser.add_argument("--seed", type=int, default=314159)
    parser.add_argument(
        "--csv", type=Path, help="also write one row per tile, scheme and input width"
    )
    args = parser.parse_args()
    if args.trials < 1:
        parser.error("trials must be positive")
    receiver = Receiver()
    report = {
        "seed": args.seed,
        "trials": args.trials,
        "rank48_source": PLINOPT_DATA,
        "rank48_factors": [*FACTORS, PLINOPT_SCHEDULE],
        "credit": "PLinOpt by J-G. Dumas, B. Grenet, C. Pernet and A. Sedoglavic. CeCILL-B 1.0. See scripts/packings/NOTICE.",
        "receiver": asdict(receiver),
        "optical_model": "Uniform [-1,1) inputs rounded once to signed Q1.(b-1) before exact linear encoding. Ideal DAC after encoding, one coherent balanced receiver per product, L1 full scale per arm. Independent Gaussian phase (rad) and relative field gain errors. Same positive quadrature leakage coefficient in both arms and all lanes, so leakage products can add coherently. Ideal ADC without quantization or clipping, exact linear decoding.",
        "noise_reference": "Frobenius signal and error powers relative to the unquantized product. Loss relative to same-size schoolbook at equal sigma and bits. Minima and paired maxima describe only sampled tiles.",
        "gate_model": "Guarded uniform widths per plane from interval bounds. Out-of-place additions copy the first operand and prepare then erase the shifted second. Recant Cuccaro MAJ/UMA per bit. Signed partial products use a controlled row, addition or sign subtraction, then row erasure. Copy the exact result and reverse all work.",
        "workspace_model": "Serial schedule. Peak ancillas retain all earlier linear results and products plus a carry and a temporary operand or partial row. Shifted multiplier controls share a zero per padded operand. Workspace includes reserved input and output registers.",
        "fixed_model": "Four full-scale probes plus trials at 8 and 16 bits. SNR uses trials only. Narrow pre-adds wrap at b bits, multiplication and accumulation at 2b. Arithmetic right shift after decoding.",
        "energy_model": PRICE_BASIS,
        "schedule": "PLinOpt 201 uses 197 additions and four halvings implemented by binary point alignment. Other rank-48 maps use common pair elimination.",
        "search": "Recursive compositions plus steepest descent on paired inverse-transpose shears of sparse rank 48. Minimize squared Frobenius product, then unit-box bound and support. Coefficients limited to 0, ±1/2, ±1, ±2 in that orbit.",
        "pareto_axes": "Exact minimizes rank and word additions. Noise minimizes rank and maximizes the lowest sampled SNR across both precisions and noise levels. Gates minimizes total CNOT and Toffoli counts at each width.",
        "tiles": {
            n: benchmark(n, args.trials, args.seed, receiver)
            for n in ([args.size] if args.size else [4, 8])
        },
    }
    if args.csv:
        write_csv(args.csv, report)
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
