from fractions import Fraction

from .fixed import layout
from .reversible import copy_profile, gate_counts, workspace

CNOT_AJ = 1070
REPORT_BITS = (8, 16, 24, 32, 48, 64)
SWEEP = range(REPORT_BITS[0], REPORT_BITS[-1] + 1)
PRICE_BASIS = {
    "cnot_aJ": CNOT_AJ,
    "source": "WIN-S10 single-bit XOR2 used as a CNOT proxy. No measured Toffoli price.",
    "reference_only": "WIN-S11 R4LAL_2S_MAC_ROW_HIER_V2 at 63.60 fJ/MAC uses 2-bit activations, ternary weights (active ±1) and a 4-bit accumulator, two active MACs per PE per cycle. Excluded from integer multiplier pricing.",
    "estimate": "CNOT component in fJ plus total_toffoli times the unknown Toffoli price. Equal-gate sensitivity assumes one CNOT price per Toffoli. Includes copies and reversal. Excludes routing, storage and clock energy.",
    "threshold": "A hypothetical uniform product price divided by the price of one forward bit addition. Strict inequalities exclude ties. Ratios 10 and 30 are dimensionless scenarios, independent of the gate estimates. Negative deltas save forward bit-add equivalents.",
    "widths": "First strict win in the integer sweep from 8 through 64 input bits. Both gate types must fall for a strict win independent of their relative price. Null means no win in this range. Gate counts are derived from the same schedule and checked against full replay at 8 and 16 bits.",
}


def crossover(rank, linear, base_rank, base_linear):
    saved = base_rank - rank
    if not saved:
        return "always" if linear < base_linear else "never"
    threshold = Fraction(linear - base_linear, saved)
    if saved > 0:
        return f">{threshold}" if threshold > 0 else "always"
    return f"<{threshold}" if threshold > 0 else "never"


def sweep(tile, fixed):
    profiles = [copy_profile(p) for p in tile.planes]
    forms = [p.expanded() for p in tile.planes]
    costs = {}
    for bits in SWEEP:
        widths = layout(tile, bits, forms)
        counts = gate_counts(tile, bits, widths, profiles)
        counts.update(workspace(tile, bits, widths))
        if bits in fixed:
            if any(fixed[bits][key] != value for key, value in counts.items()):
                raise ArithmeticError("resource model disagrees with gate replay")
        gates = counts["total_cnot"] + counts["total_toffoli"]
        costs[bits] = {
            "left_bits": widths.left,
            "right_bits": widths.right,
            "accumulator_bits": widths.accumulator,
            **counts,
            "forward_bit_adds": counts["adder_cnot"] // 8,
            "total_gates": gates,
            "adder_cnot_fJ": counts["adder_cnot"] * CNOT_AJ / 1000,
            "multiplier_cnot_fJ": counts["multiplier_cnot"] * CNOT_AJ / 1000,
            "cnot_fJ": counts["total_cnot"] * CNOT_AJ / 1000,
            "equal_gate_fJ": gates * CNOT_AJ / 1000,
        }
    return costs


def compare(rows):
    baselines = {
        r["scheme"]: r for r in rows if r["scheme"] in ("schoolbook", "Strassen")
    }
    for row in rows:
        sweep_costs = row["energy"]
        row["first_win_bits"] = {}
        for name, baseline in baselines.items():
            ref = baseline["energy"]
            for metric in ("total_cnot", "total_toffoli", "total_gates"):
                row["first_win_bits"][f"{name}_{metric}"] = next(
                    (b for b in SWEEP if sweep_costs[b][metric] < ref[b][metric]), None
                )
            row["first_win_bits"][f"{name}_both_gate_types"] = next(
                (
                    b
                    for b in SWEEP
                    if sweep_costs[b]["total_cnot"] < ref[b]["total_cnot"]
                    and sweep_costs[b]["total_toffoli"] < ref[b]["total_toffoli"]
                ),
                None,
            )
            for bits in REPORT_BITS:
                entry = sweep_costs[bits]
                adds = entry["forward_bit_adds"]
                base_adds = ref[bits]["forward_bit_adds"]
                entry[f"bit_add_break_even_vs_{name}"] = crossover(
                    row["rank"], adds, baseline["rank"], base_adds
                )
                for ratio in (10, 30):
                    entry[f"bit_add_delta_vs_{name}_at_{ratio}"] = (
                        adds - base_adds + ratio * (row["rank"] - baseline["rank"])
                    )
    for row in rows:
        row["energy"] = {b: row["energy"][b] for b in REPORT_BITS}
