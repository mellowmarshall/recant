from collections import Counter
from dataclasses import dataclass, field
from itertools import combinations
from typing import NamedTuple


class Tap(NamedTuple):
    index: int
    scale: int = 1

    def times(self, scale: int):
        return Tap(self.index, self.scale * scale)


@dataclass
class Linear:
    inputs: int
    denominator: int = 1
    gates: list[tuple[Tap, Tap]] = field(default_factory=list)
    outputs: list[Tap] = field(default_factory=list)

    def combine(self, a: Tap, b: Tap) -> Tap:
        if b.scale > 0 and a.scale < 0:
            a, b = b, a
        sign = -1 if a.scale < 0 else 1
        self.gates.append((a.times(sign), b.times(sign)))
        return Tap(self.inputs + len(self.gates) - 1, sign)

    def finish(self, taps):
        for t in taps:
            self.outputs.append(self.combine(Tap(0, 0), t) if t.scale < 0 else t)
        return self

    def inline(self, program, args):
        wires = list(args)

        def read(t):
            return wires[t.index].times(t.scale)

        for a, b in program.gates:
            wires.append(self.combine(read(a), read(b)))
        return [read(t) for t in program.outputs]

    def rows(self):
        return self.expanded()[1]

    def expanded(self):
        wires = [{i: 1} for i in range(self.inputs)]

        def scaled(t):
            return {i: v * t.scale for i, v in wires[t.index].items() if t.scale}

        for a, b in self.gates:
            row = scaled(a)
            for i, v in scaled(b).items():
                row[i] = row.get(i, 0) + v
            wires.append({i: v for i, v in row.items() if v})
        return wires, [scaled(t) for t in self.outputs]


def signed_pair(a, b):
    return (a, b) if a.scale > 0 else (a.times(-1), b.times(-1))


def synthesize(matrix, denominator=1):
    program = Linear(len(matrix[0]), denominator)
    forms = []
    for row in matrix:
        if len(row) != program.inputs or not any(row):
            raise ValueError("empty or ragged linear form")
        if any(abs(x) & (abs(x) - 1) for x in row):
            raise ValueError("only signed shifts are supported")
        forms.append([Tap(i, c) for i, c in enumerate(row) if c])

    while True:
        counts = Counter(
            signed_pair(a, b) for row in forms for a, b in combinations(row, 2)
        )
        if not counts or max(counts.values()) < 2:
            break
        (a, b), _ = counts.most_common(1)[0]
        if [a.times(-1), b.times(-1)] in forms:
            a, b = a.times(-1), b.times(-1)
        common = program.combine(a, b)
        for row in forms:
            for sign in (1, -1):
                x, y = a.times(sign), b.times(sign)
                if x in row and y in row:
                    row.remove(x)
                    row.remove(y)
                    row.append(common.times(sign))
                    break

    def reduce_row(row):
        value = row[0]
        for term in row[1:]:
            value = program.combine(value, term)
        return value

    return program.finish(reduce_row(row) for row in forms)


@dataclass(frozen=True)
class Tile:
    n: int
    u: Linear
    v: Linear
    w: Linear

    @property
    def rank(self):
        return len(self.u.outputs)

    @property
    def planes(self):
        return self.u, self.v, self.w


def block_order(outer, inner):
    n = outer * inner
    return [
        (i * inner + a) * n + j * inner + b
        for i in range(outer)
        for j in range(outer)
        for a in range(inner)
        for b in range(inner)
    ]


def compose(outer: Tile, inner: Tile) -> Tile:
    order = block_order(outer.n, inner.n)
    size = inner.n**2

    def encode(first, second):
        p = Linear(len(order), first.denominator * second.denominator)
        columns = [p.inline(first, map(Tap, order[k::size])) for k in range(size)]
        return p.finish(t for block in zip(*columns) for t in p.inline(second, block))

    w = Linear(outer.rank * inner.rank, outer.w.denominator * inner.w.denominator)
    blocks = [
        w.inline(inner.w, map(Tap, range(k, k + inner.rank)))
        for k in range(0, w.inputs, inner.rank)
    ]
    columns = [w.inline(outer.w, args) for args in zip(*blocks)]
    result = [None] * len(order)
    for index, tap in zip(
        order, (t for row in zip(*columns) for t in row), strict=True
    ):
        result[index] = tap
    return Tile(
        outer.n * inner.n,
        encode(outer.u, inner.u),
        encode(outer.v, inner.v),
        w.finish(result),
    )
