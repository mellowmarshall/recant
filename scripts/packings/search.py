from fractions import Fraction
from itertools import permutations, product
from math import prod

from .constructions import polynomial, power, schoolbook, strassen, winograd
from .linear import compose
from .short_schedule import short_schedule
from .rank48 import ACCURATE, SPARSE, coefficients, half_units


def shear(plane, target, source, sign, stride):
    start = stride * target
    offset = stride * (source - target)
    indices = range(start, start + 4) if stride == 4 else range(start, 16, 4)
    result = []
    for row in plane:
        changed = list(row)
        for i in indices:
            changed[i] += sign * row[i + offset]
            if abs(changed[i]) not in (0, 1, 2, 4):
                return None
        result.append(tuple(changed))
    return tuple(result)


def neighbors(terms):
    axes = ((0, 1, 1, 4), (0, 4, 2, 4), (1, 1, 2, 1))
    for (left, a, right, b), (i, j), sign in product(
        axes, permutations(range(4), 2), (-1, 1)
    ):
        candidate = list(terms)
        candidate[left] = shear(terms[left], i, j, sign, a)
        candidate[right] = shear(terms[right], j, i, -sign, b)
        if None not in candidate:
            yield tuple(candidate)


def score(terms):
    u, v, w = terms
    mass = [sum(map(abs, x)) * sum(map(abs, y)) for x, y in zip(u, v)]
    bound = max(sum(abs(x) * m for x, m in zip(col, mass)) for col in zip(*w))
    squares = prod(sum(c * c for row in plane for c in row) for plane in terms)
    return (
        squares,
        bound,
        sum(bool(c) for plane in terms for row in plane for c in row),
    )


def descend(terms):
    while True:
        best = min(neighbors(terms), key=score, default=terms)
        if score(best) >= score(terms):
            return terms
        terms = best


def candidates(n):
    if n not in (4, 8):
        raise ValueError("select a 4 or 8 tile")
    levels = n.bit_length() - 1
    yield "schoolbook", schoolbook(n)
    for name, base in (("Strassen", strassen()), ("Winograd", winograd())):
        yield name, power(base, levels)
        for depth in range(1, levels):
            yield (
                f"{name}^{depth} x schoolbook",
                compose(power(base, depth), schoolbook(n >> depth)),
            )
    yield "polynomial", power(polynomial(), levels)
    yield "Strassen x polynomial", compose(power(strassen(), levels - 1), polynomial())
    sparse = coefficients(SPARSE)
    for label, base in (
        ("accurate", half_units(coefficients(ACCURATE))),
        ("sparse", half_units(sparse)),
        ("shear", half_units(descend(sparse))),
        ("short", short_schedule()),
    ):
        if n == 4:
            yield label, base
        else:
            yield f"{label} x Strassen", compose(base, strassen())
            yield f"{label} x Winograd", compose(base, winograd())


def objectives(row):
    return (
        row["rank"],
        row["adds"],
        row["signed_numerator_bits"],
        row["max_denominator"],
        Fraction(row["max_abs_w"]),
        Fraction(row["frobenius_product_squared"]),
        Fraction(row["unit_box_amplification_bound"]),
        *(r["adder_cnot"] for r in row["fixed"].values()),
        *(r["total_cnot"] for r in row["fixed"].values()),
        *(r["total_toffoli"] for r in row["fixed"].values()),
        *(r["accumulator_bits"] for r in row["fixed"].values()),
    )


def frontier(costs):
    for point in costs:
        yield not any(
            other != point and all(a <= b for a, b in zip(other, point, strict=True))
            for other in costs
        )


def pareto(rows):
    costs = [objectives(r) for r in rows]
    sampled = [
        cost
        + tuple(-m["min_snr_db"] for m in row["mzi"])
        + tuple(m["max_paired_loss_db"] for m in row["mzi"])
        for row, cost in zip(rows, costs)
    ]
    for row, exact, noisy in zip(rows, frontier(costs), frontier(sampled)):
        row["pareto_exact"] = exact
        row["pareto_with_noise"] = noisy
