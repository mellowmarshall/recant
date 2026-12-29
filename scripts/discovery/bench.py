import numpy as np
from circuit import baseline
from measure import measure
from search import METHOD, rank, scheduled_mac2
from spice import vectors
from stages import layout
from r4lal import deck


def baselines():
    return {
        "relu": baseline("relu", 8),
        "clamp": baseline("clamp", 8),
        "mac2_raw": baseline("mac", 2),
        "mac2_scheduled": scheduled_mac2().compile("mac", 2),
    }


def benchmark(pdk, folder, c):
    inputs = vectors(c.kind)
    if len(set(inputs)) != len(inputs) or len(inputs) < 16:
        raise ValueError("insufficient distinct physical vectors")
    rows = []
    for i, words in enumerate(inputs):
        row = measure(folder / str(i), c, words, pdk, corrupt=True)
        rows.append(row | dict(input=words))
    var = np.var([r["rise_ff"] for r in rows], axis=0)
    means = {
        name: float(np.mean([row[name] for row in rows]))
        for name in ("energy_fj", "trap_fj", "mos_fj", "storage_fj", "feeder_fj")
    }
    worst = {
        name: max(row[name] for row in rows) for name in ("max_error_v", "residual_pct")
    }
    return (
        means
        | worst
        | dict(
            variance_ff2=float(var.mean()),
            phases_ff2=var.tolist(),
            bits_each_way=sum(row["bits_per_direction"] for row in rows),
            vectors=len(rows),
            stages=layout(c)[2],
            transistors=deck(pdk, c, inputs[0])[0].count("\nM"),
            traces=rows,
        )
    )


def comparison(before, after):
    if [t["input"] for t in before["traces"]] != [t["input"] for t in after["traces"]]:
        raise ValueError("unpaired physical vectors")
    return {
        key: 100 * (after[key] / before[key] - 1) if before[key] else None
        for key in ("energy_fj", "variance_ff2", "trap_fj")
    }


def summary(results, physical, axioms):
    search = {}
    for result in results:
        tag = f"{result['kind']}{result['n']}"
        trials = result["trials"]
        winner = min(
            (t for t in trials if not t["random"]),
            key=lambda t: rank(t["best"]["metrics"]),
        )
        search[tag] = dict(
            designs={key: result[key]["metrics"] for key in result["designs"]},
            seeds=[t["seed"] for t in trials if not t["random"]],
            attempts_per_seed=winner["budget"],
            best_seed=winner["seed"],
            best_edits=winner["best_edits"],
            random_walk_best_J_fj=min(
                t["best"]["metrics"]["J_fj"] for t in trials if t["random"]
            ),
        )
    changes = {
        name: comparison(physical[name], physical[name.split("_")[0] + "_best"])
        for name in ("relu8_raw", "clamp8_raw", "mac2_raw", "mac2_scheduled")
    }
    clamp = search["clamp8"]["designs"]
    proxy_change = clamp["best"]["variance_ff2"] - clamp["baseline"]["variance_ff2"]
    variance_change = changes["clamp8_raw"]["variance_ff2"]
    return dict(
        method=METHOD,
        control="Equal-budget random walk. Each valid edit becomes the next parent, regardless of score.",
        mac2_scheduled=(
            "The fixed 13-gate Cuccaro schedule computes the high product two CNOTs "
            "later and resets it two CNOTs earlier. Both rows retain their original gates."
        ),
        search=search,
        axioms=axioms,
        physical={
            label: {k: v for k, v in row.items() if k != "traces"}
            for label, row in physical.items()
        },
        best_vs_baseline_pct=changes,
        limitations=dict(
            mac8="Exhaustive digital verification and Lean 4.36 proofs only. No unfolded 8-bit SPICE measurement.",
            mac2=(
                "16 vectors with c = (a + 2*b) mod 4. Load variance applies only to this set. "
                "Baseline selection included pilot measurements of (0,0,0) and (3,3,1) from this set."
            ),
            trap_fj="Weak clamp and reset device work only. Other internal MOS trap mechanisms are excluded.",
            clamp8=dict(
                proxy="The variance proxy omits CX fanout and coupling.",
                live_change_pct=changes["clamp8_raw"],
                live_variance_ff2=[
                    physical[name]["variance_ff2"]
                    for name in ("clamp8_raw", "clamp8_best")
                ],
                opposite_variance_direction=bool(
                    variance_change is not None and variance_change * proxy_change < 0
                ),
                guidance="Unsuitable for variance-critical resonant designs."
                if variance_change is not None and variance_change > 0
                else "Check measured variance before use.",
            ),
        ),
    )
