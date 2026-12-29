from itertools import product

from .linear import Tile, compose, synthesize


def bilinear(n, u, v, w, scales=(1, 1, 1)):
    return Tile(n, *(synthesize(m, d) for m, d in zip((u, v, w), scales, strict=True)))


def schoolbook(n):
    terms = list(product(range(n), repeat=3))
    basis = [[int(i == j) for j in range(n * n)] for i in range(n * n)]
    return bilinear(
        n,
        [basis[i * n + j] for i, j, k in terms],
        [basis[j * n + k] for i, j, k in terms],
        list(zip(*(basis[i * n + k] for i, j, k in terms))),
    )


def signs(*rows):
    return [[{"+": 1, "-": -1, ".": 0}[c] for c in row] for row in rows]


def strassen():
    return bilinear(
        2,
        signs("+..+", "..++", "+...", "...+", "++..", "-.+.", ".+.-"),
        signs("+..+", "+...", ".+.-", "-.+.", "...+", "++..", "..++"),
        signs("+..+-.+", "..+.+..", ".+.+...", "+-+..+."),
    )


def winograd():
    return bilinear(
        2,
        signs("+...", ".+..", "++--", "...+", "..++", "-.++", "+.-."),
        signs("+...", "..+.", "...+", "+--+", "-+..", "+-.+", ".-.+"),
        signs("++.....", "+.+.++.", "+..-.++", "+...+++"),
    )


def polynomial():
    u, v, w = [], [], []
    for i, j, x in product(range(2), range(2), (-1, 1)):
        u.append([x**k if row == i else 0 for row, k in product(range(2), repeat=2)])
        v.append([x**k if col == j else 0 for k, col in product(range(2), repeat=2)])
        w.append([int(out == 2 * i + j) for out in range(4)])
    return bilinear(2, u, v, list(zip(*w)), (1, 1, 2))


def power(tile, levels):
    result = tile
    for _ in range(1, levels):
        result = compose(tile, result)
    return result
