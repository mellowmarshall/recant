from fractions import Fraction
from math import prod, sqrt

from .linear import Tile


def exact_rows(tile: Tile):
    m = tile.n**2
    for plane, inputs, outputs in zip(
        tile.planes, (m, m, tile.rank), (tile.rank, tile.rank, m)
    ):
        d = plane.denominator
        if type(d) is not int or d <= 0 or d & (d - 1):
            raise ValueError("expected a positive power of two")
        if plane.inputs != inputs or len(plane.outputs) != outputs:
            raise ValueError("inconsistent dimensions")
        rows = plane.rows()
        if any(type(x) is not int for row in rows for x in row.values()):
            raise TypeError("non-integral numerator")
        yield [{i: Fraction(x, d) for i, x in row.items()} for row in rows]


def residual_blocks(tile: Tile):
    u, v, w = exact_rows(tile)
    n = tile.n
    m = n * n
    products = [
        [(i * m + j, x * y) for i, x in left.items() for j, y in right.items()]
        for left, right in zip(u, v, strict=True)
    ]
    zero = Fraction(0)
    for out, weights in enumerate(w):
        actual = [zero] * (m * m)
        for r, scale in weights.items():
            for index, value in products[r]:
                actual[index] += scale * value
        p, q = divmod(out, n)
        for j in range(n):
            actual[(p * n + j) * m + j * n + q] -= 1
        yield actual


def prove(tile: Tile):
    checked = 0
    largest = Fraction(0)
    for actual in residual_blocks(tile):
        largest = max(largest, max(map(abs, actual)))
        checked += len(actual)
    return checked, largest


def metrics(tile: Tile):
    u, v, w = exact_rows(tile)
    coeffs = [x for plane in (u, v, w) for row in plane for x in row.values()]
    squares = prod(
        sum(x * x for row in plane for x in row.values()) for plane in (u, v, w)
    )
    weights = [
        sum(map(abs, a.values())) * sum(map(abs, b.values())) for a, b in zip(u, v)
    ]
    amplification = max(sum(abs(x) * weights[r] for r, x in row.items()) for row in w)
    return {
        "rank": tile.rank,
        "adds": sum(len(p.gates) for p in tile.planes),
        "signed_numerator_bits": 1 + max(abs(x.numerator).bit_length() for x in coeffs),
        "max_denominator": max(x.denominator for x in coeffs),
        "max_abs_w": str(max(abs(x) for row in w for x in row.values())),
        "frobenius_product_squared": str(squares),
        "frobenius_product": sqrt(squares),
        "unit_box_amplification_bound": str(amplification),
    }
