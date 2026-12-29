from fractions import Fraction

XOR_ATTOJOULE = 1070
MAC_ATTOJOULE = 63600
PRICES = {
    "10": 10 * XOR_ATTOJOULE,
    "30": 30 * XOR_ATTOJOULE,
    "63.60/1.070": MAC_ATTOJOULE,
}


def crossover(rank, linear, base_rank, base_linear):
    saved = base_rank - rank
    if not saved:
        return "always" if linear < base_linear else "never"
    threshold = Fraction(linear - base_linear, saved)
    if saved > 0:
        return f">{threshold}" if threshold > 0 else "always"
    return f"<{threshold}" if threshold > 0 else "never"


def counts(row):
    return {
        "word_add": row["adds"],
        **{
            f"forward_bit_add_{bits}": fixed["adder_cnot"] // 8
            for bits, fixed in row["fixed"].items()
        },
        **{
            f"adder_cnot_{bits}": fixed["adder_cnot"]
            for bits, fixed in row["fixed"].items()
        },
    }


def estimate(row, baselines):
    return {
        model: {
            "fJ": {
                label: (mac * row["rank"] + XOR_ATTOJOULE * linear) / 1000
                for label, mac in PRICES.items()
            },
            "beats_at_ratio": {
                name: crossover(row["rank"], linear, base["rank"], counts(base)[model])
                for name, base in baselines.items()
            },
        }
        for model, linear in counts(row).items()
    }
