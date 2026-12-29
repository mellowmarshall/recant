import numpy as np
from measure import measure
from spice import vectors
from stages import layout
from r4lal import deck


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
