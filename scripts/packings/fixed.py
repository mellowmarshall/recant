from dataclasses import dataclass
from itertools import product
from math import log10, prod

from .linear import Tile
from .reversible import replay


def signed_bits(x):
    return 1 + (x if x >= 0 else ~x).bit_length()


def bounds(forms, inputs):
    temporary, result = forms

    def interval(row):
        lo = hi = 0
        for index, scale in row.items():
            a, b = inputs[index]
            lo += scale * (a if scale > 0 else b)
            hi += scale * (b if scale > 0 else a)
        return lo, hi

    wires = [interval(row) for row in temporary]
    outputs = [interval(row) for row in result]
    width = max(signed_bits(x) for pair in wires + outputs for x in pair)
    return outputs, width


@dataclass(frozen=True)
class Layout:
    left: int
    right: int
    accumulator: int


def layout(tile: Tile, bits, forms=None):
    u, v, w = forms or [p.expanded() for p in tile.planes]
    half = 1 << (bits - 1)
    inputs = [(-half, half - 1)] * tile.n**2
    a, left = bounds(u, inputs)
    b, right = bounds(v, inputs)
    products = []
    for x, y in zip(a, b):
        values = [i * j for i, j in product(x, y)]
        products.append((min(values), max(values)))
    _, acc = bounds(w, products)
    return Layout(left, right, acc)


def wrap(x, width):
    half = 1 << (width - 1)
    return (x + half) % (half * 2) - half


def execute(plane, inputs, width):
    wires = list(inputs)
    peak = max(map(abs, wires))
    for (i, a), (j, b) in plane.gates:
        value = wires[i] * a + wires[j] * b
        peak = max(peak, abs(value))
        wires.append(wrap(value, width))
    outputs = [wrap(wires[i] * scale, width) for i, scale in plane.outputs]
    return outputs, max(peak, max(map(abs, outputs)))


def evaluate(tile, a, b, widths):
    x, _ = execute(tile.u, a, widths.left)
    y, _ = execute(tile.v, b, widths.right)
    terms = [wrap(i * j, widths.left + widths.right) for i, j in zip(x, y)]
    result, peak = execute(tile.w, terms, widths.accumulator)
    return result, peak


def multiply(a, b, n):
    return [
        sum(x * y for x, y in zip(a[i : i + n], b[j::n]))
        for i in range(0, n * n, n)
        for j in range(n)
    ]


def extremes(n, bits):
    low = -(1 << (bits - 1))
    high = ~low
    size = n * n
    yield [low] * size, [low] * size
    yield [high] * size, [low] * size
    yield [low, high] * (size // 2), [high, low] * (size // 2)
    yield (
        [high if i % (n + 1) == 0 else 0 for i in range(size)],
        [low, high] * (size // 2),
    )


def fixed_bench(tile, bits, cases, targets):
    widths = layout(tile, bits)
    narrow = Layout(bits, bits, bits * 2)
    denominator = prod(p.denominator for p in tile.planes)
    peak = failures = count = 0
    energy = guarded_error = narrow_error = 0.0
    scale = 1 << (2 * bits - 2)
    stress = list(extremes(tile.n, bits))
    inputs = stress + cases
    expected = []
    for (a, b), target in zip(inputs, [None] * len(stress) + targets, strict=True):
        exact = multiply(a, b, tile.n)
        expected.append(exact)
        guarded, observed = evaluate(tile, a, b, widths)
        if guarded != [x * denominator for x in exact]:
            raise ArithmeticError("guarded fixed-point mismatch")
        peak = max(peak, observed)
        limited, _ = evaluate(tile, a, b, narrow)
        failures += sum(x // denominator != y for x, y in zip(limited, exact))
        count += len(exact)
        if target is not None:
            energy += sum(t * t for t in target)
            guarded_error += sum((x / scale - t) ** 2 for x, t in zip(exact, target))
            narrow_error += sum(
                (x // denominator / scale - t) ** 2 for x, t in zip(limited, target)
            )
    return {
        "input_bits": bits,
        "operand_bits": [widths.left, widths.right],
        "accumulator_bits": widths.accumulator,
        "observed_peak_abs": peak,
        "fraction_guard_bits": denominator.bit_length() - 1,
        "guarded_mismatches": 0,
        "narrow_mismatches": failures,
        "entries": count,
        "guarded_snr_db": 10 * log10(energy / guarded_error),
        "narrow_snr_db": 10 * log10(energy / narrow_error),
        "narrow_enob_loss": log10(narrow_error / guarded_error) / (2 * log10(2)),
        **replay(tile, bits, widths, inputs, expected),
    }
