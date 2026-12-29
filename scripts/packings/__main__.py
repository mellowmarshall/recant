import argparse
import json
from dataclasses import asdict

from .energy import MAC_ATTOJOULE, XOR_ATTOJOULE, estimate
from .fixed import fixed_bench
from .photonic import Receiver, noise_report, quantize, samples
from .proof import metrics, prove
from .rank48 import SOURCE
from .search import candidates, pareto


def benchmark(n, trials, seed, receiver):
    source = list(samples(n, trials, seed))
    targets = [c for a, b, c in source]
    inputs = {
        bits: [(quantize(a, bits), quantize(b, bits)) for a, b, c in source]
        for bits in (8, 16)
    }
    rows = []
    reference = {}
    for name, tile in candidates(n):
        checked, residual = prove(tile)
        if checked != n**6 or residual:
            raise ArithmeticError(
                f"{name} failed exact verification ({checked}, {residual})"
            )
        rows.append(
            {
                "scheme": name,
                "entries_checked": checked,
                "max_rational_residual": str(residual),
                **metrics(tile),
                "fixed": {
                    bits: fixed_bench(tile, bits, cases, targets)
                    for bits, cases in inputs.items()
                },
                "mzi": [
                    noise_report(
                        tile, cases, targets, bits, sigma, seed + 1, receiver, reference
                    )
                    for bits, cases in inputs.items()
                    for sigma in (1e-3, 1e-2)
                ],
            }
        )
    baselines = {
        r["scheme"]: r for r in rows if r["scheme"] in ("schoolbook", "Strassen")
    }
    for row in rows:
        row["energy"] = estimate(row, baselines)
    pareto(rows)
    return rows


def main():
    parser = argparse.ArgumentParser(
        description="Prove dyadic tile circuits and print CPU simulation results as JSON.",
        epilog="The polynomial kernel averages (A0+x A1)(B0+x B1) at x=±1 to recover the constant term modulo x²−1. Composition repeats this packing for block indices.",
    )
    parser.add_argument("--size", type=int, choices=(4, 8), help="default runs both")
    parser.add_argument("--trials", type=int, default=256)
    parser.add_argument("--seed", type=int, default=314159)
    args = parser.parse_args()
    if args.trials < 1:
        parser.error("trials must be positive")
    receiver = Receiver()
    report = {
        "seed": args.seed,
        "trials": args.trials,
        "rank48_source": SOURCE,
        "rank48_factors": [
            "4x4x4_48_accurate-Ginfinf128",
            "4x4x4_48_sparse-nnz616",
            "4x4x4_48_201",
        ],
        "receiver": asdict(receiver),
        "optical_model": "Uniform [-1,1) inputs rounded to signed Q1.(b-1). Exact linear maps. One coherent balanced receiver per product, L1 full scale per arm. Independent Gaussian phase (rad) and relative field gain errors. Fixed quadrature leakage. No output clipping.",
        "noise_reference": "Frobenius signal and error powers relative to the unquantized product. Loss relative to same-size schoolbook at equal sigma and bits. Minima and paired maxima are sampled, not guaranteed bounds.",
        "gate_model": "Guarded uniform widths per plane from interval bounds. Out-of-place additions copy the first operand and prepare then erase the shifted second. Recant Cuccaro MAJ/UMA per bit. Signed partial products use a controlled row, addition or sign subtraction, then row erasure. Copy the exact result and reverse all work.",
        "fixed_model": "Four full-scale probes plus trials. SNR uses trials only. Narrow pre-adds wrap at b bits, multiplication and accumulation at 2b. Arithmetic right shift after decoding.",
        "energy_model": "One MAC price per product plus one XOR price per word operation, forward bit addition, or clean linear adder CNOT. Excludes other gates, routing, and multiplier reversal from the energy proxy.",
        "schedule": "PLinOpt 201 uses 197 additions and four halvings implemented by binary point alignment. Other rank-48 maps use common pair elimination.",
        "search": "Recursive compositions plus steepest descent on paired inverse-transpose shears of sparse rank 48. Minimize squared Frobenius product, then unit-box bound and support. Coefficients limited to 0, ±1/2, ±1, ±2 in that orbit.",
        "pareto_axes": "Rank, word adds, signed numerator bits, denominator, peak output weight, squared Frobenius product, unit-box bound, adder CNOTs, total CNOTs, total Toffolis and accumulator widths at both precisions. Sampled frontier also maximizes minimum SNR and minimizes maximum paired loss at each precision and sigma.",
        "xor_aJ": XOR_ATTOJOULE,
        "mac_aJ": MAC_ATTOJOULE,
        "tiles": {
            n: benchmark(n, args.trials, args.seed, receiver)
            for n in ([args.size] if args.size else [4, 8])
        },
    }
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
