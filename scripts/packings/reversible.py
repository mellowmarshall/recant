from collections import Counter
from functools import lru_cache
from math import prod


def pack(values, width):
    return [
        sum(((value >> bit) & 1) << case for case, value in enumerate(values))
        for bit in range(width)
    ]


def registers(cases, width):
    return [pack(col, width) for col in zip(*cases, strict=True)]


@lru_cache(maxsize=64)
def cuccaro(width):
    gates = []
    for i in range(width):
        a, b, c = i, width + 1 + i, i + 1
        gates.extend(((c, b), (c, a), (a, b, c)))
    for i in reversed(range(width)):
        a, b, c = i, width + 1 + i, i + 1
        gates.extend(((a, b, c), (c, a), (a, b)))
    return gates


def ripple(src, dst, subtract, counts, kind):
    bits = [0, *src, *dst]
    program = cuccaro(len(src))
    for gate in reversed(program) if subtract else program:
        if len(gate) == 2:
            a, b = gate
            bits[b] ^= bits[a]
        else:
            a, b, c = gate
            bits[c] ^= bits[a] & bits[b]
    if bits[0] or bits[1 : len(src) + 1] != src:
        raise ArithmeticError("carry or source not restored")
    counts[kind + "_cnot"] += len(program) - 2 * len(src)
    counts[kind + "_toffoli"] += 2 * len(src)
    return bits[len(src) + 1 :]


def extend(word, width):
    return (word + [word[-1]] * max(0, width - len(word)))[:width]


def shifted(wires, tap, width):
    if not tap.scale:
        return [0] * width
    shift = abs(tap.scale).bit_length() - 1
    return [0] * shift + extend(wires[tap.index], width - shift)


def linear(program, wires, width, counts, reverse=False):
    for a, b in reversed(program.gates) if reverse else program.gates:
        left = shifted(wires, a, width)
        right = shifted(wires, b, width)
        counts["copy_cnot"] += width - a.scale.bit_length() + 1 if a.scale else 0
        counts["copy_cnot"] += (
            2 * (width - abs(b.scale).bit_length() + 1) if b.scale else 0
        )
        dst = wires.pop() if reverse else left
        result = ripple(right, dst, (b.scale < 0) ^ reverse, counts, "adder")
        if reverse:
            if result != left:
                raise ArithmeticError("linear workspace not cleared")
        else:
            wires.append(result)
    if not reverse:
        return [shifted(wires, t, width) for t in program.outputs]


def multiplier(x, y, counts, undo=None):
    width = len(x) + len(y)
    result = [0] * width if undo is None else undo
    indices = range(len(y))
    for i in indices if undo is None else reversed(indices):
        row = [bit & y[i] for bit in extend(x, width - i)]
        counts["multiplier_toffoli"] += 2 * len(row)
        minus = (i == len(y) - 1) ^ (undo is not None)
        result[i:] = ripple(row, result[i:], minus, counts, "multiplier")
    if undo is not None and any(result):
        raise ArithmeticError("product not cleared")
    return result


def replay(tile, bits, widths, cases, expected):
    counts = Counter()
    left = registers([a for a, b in cases], bits)
    right = registers([b for a, b in cases], bits)
    x = linear(tile.u, left, widths.left, counts)
    y = linear(tile.v, right, widths.right, counts)
    products = [multiplier(a, b, counts) for a, b in zip(x, y, strict=True)]
    outputs = linear(tile.w, products, widths.accumulator, counts)
    shift = prod(p.denominator for p in tile.planes).bit_length() - 1
    width = 2 * bits + tile.n.bit_length() - 1
    copied = [word[shift : shift + width] for word in outputs]
    counts["copy_cnot"] += width * len(outputs)
    if copied != registers(expected, width) or any(
        any(word[:shift]) for word in outputs
    ):
        raise ArithmeticError("bit-sliced product mismatch")
    linear(tile.w, products, widths.accumulator, counts, True)
    for a, b, p in zip(x, y, products, strict=True):
        multiplier(a, b, counts, p)
    linear(tile.v, right, widths.right, counts, True)
    linear(tile.u, left, widths.left, counts, True)
    counts["total_cnot"] = (
        counts["copy_cnot"] + counts["multiplier_cnot"] + counts["adder_cnot"]
    )
    counts["total_toffoli"] = counts["multiplier_toffoli"] + counts["adder_toffoli"]
    counts.update(workspace(tile, bits, widths))
    return dict(counts)


def workspace(tile, bits, widths):
    left, right, acc = widths.left, widths.right, widths.accumulator
    product = left + right
    retained = peak = 0
    for plane, width in ((tile.u, left), (tile.v, right)):
        if plane.gates:
            retained += len(plane.gates) * width
            peak = max(peak, retained + width + 1)
    retained += tile.rank * product
    padding = sum(any(t.scale > 1 for t in plane.outputs) for plane in (tile.u, tile.v))
    peak = max(peak, retained + product + 1 + padding)
    if tile.w.gates:
        peak = max(peak, retained + (len(tile.w.gates) + 1) * acc + 1)
    io = tile.n**2 * (4 * bits + tile.n.bit_length() - 1)
    return {"ancilla_bits": peak, "workspace_bits": peak + io}


def copy_profile(plane):
    words = omitted = 0
    for a, b in plane.gates:
        for tap, repeat in ((a, 1), (b, 2)):
            if tap.scale:
                words += repeat
                omitted += repeat * (abs(tap.scale).bit_length() - 1)
    return len(plane.gates), words, omitted


def gate_counts(tile, bits, widths, profiles):
    left, right = widths.left, widths.right
    linear = 0
    copies = 0
    for (adds, words, omitted), width in zip(
        profiles, (left, right, widths.accumulator), strict=True
    ):
        linear += adds * width
        copies += words * width - omitted
    copies = 2 * copies + tile.n**2 * (2 * bits + tile.n.bit_length() - 1)
    partial = tile.rank * right * (2 * left + right + 1) // 2
    return {
        "adder_cnot": 8 * linear,
        "adder_toffoli": 4 * linear,
        "copy_cnot": copies,
        "multiplier_cnot": 8 * partial,
        "multiplier_toffoli": 8 * partial,
        "total_cnot": 8 * (linear + partial) + copies,
        "total_toffoli": 4 * linear + 8 * partial,
    }
