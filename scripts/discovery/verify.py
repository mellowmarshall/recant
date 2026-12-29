from functools import lru_cache
import numpy as np
import z3

from circuit import execute, primitives


def exhaustive(circuit):
    n = circuit.n
    width = 1 << n
    size = width**2
    one = (1 << size) - 1
    x = np.arange(size, dtype=np.uint32) % width
    y = np.arange(size, dtype=np.uint32) // width

    def encode(word):
        return [
            int.from_bytes(np.packbits((word >> i) & 1, bitorder="little"), "little")
            for i in range(n)
        ]

    left, right = encode(x), encode(y)
    mac = circuit.kind == "mac"
    ancilla = [0] * (circuit.wires - circuit.inputs)
    dirty = set()
    gates = primitives(circuit.gates)
    for c in range(width if mac else 1):
        if mac:
            src = left + right + [one if c >> i & 1 else 0 for i in range(n)]
            dest = left + right + encode(x * y + c)
        else:
            maximum = width // (4 if circuit.kind == "clamp" else 2) - 1
            src = left + right
            dest = left + encode(
                y ^ np.where(x >= width // 2, 0, np.minimum(x, maximum))
            )
        for inputs, outputs, ops in [(src, dest, gates), (dest, src, gates[::-1])]:
            actual = execute(inputs + ancilla, ops, one)
            if actual[: circuit.inputs] != outputs:
                raise ValueError(("functional mismatch", circuit.kind, c))
            dirty.update(i for i, v in enumerate(actual[circuit.inputs :]) if v)
    return dict(
        states=1 << circuit.inputs, garbage_bits=len(dirty), dirty_ancilla=sorted(dirty)
    )


def prove(formula):
    solver = z3.SolverFor("QF_BV")
    solver.set(timeout=30000)
    solver.add(z3.Not(formula))
    status = solver.check()
    if status != z3.unsat:
        raise ValueError(
            solver.model() if status == z3.sat else solver.reason_unknown()
        )


@lru_cache(maxsize=4096)
def miter(kind, n, wires, j, gates):
    x, y, c = z3.BitVecs("x y c", n)
    if kind == "mac":
        src = [x, y, c]
        dest = [x, y, c + z3.If(z3.Extract(j, j, y) == 1, x << j, 0)]
    else:
        limit = (1 << (n - (2 if kind == "clamp" else 1))) - 1
        src = [x, y]
        dest = [x, y ^ z3.If(x < 0, 0, z3.If(x > limit, limit, x))]

    def unpack(words):
        return [z3.Extract(i, i, a) for a in words for i in range(n)] + [
            z3.BitVecVal(0, 1)
        ] * (wires - n * len(words))

    a, b = unpack(src), unpack(dest)
    ops = primitives(gates)
    for before, after, seq in [(a, b, ops), (b, a, ops[::-1])]:
        actual = execute(before, seq, z3.BitVecVal(1, 1))
        prove(z3.And(*[p == q for p, q in zip(actual, after, strict=True)]))


def certify(circuit, rows):
    n = circuit.n
    if tuple(g for row in rows for g in row) != circuit.gates or len(rows) != (
        n if circuit.kind == "mac" else 1
    ):
        raise ValueError("row boundary mismatch")
    for j, row in enumerate(rows):
        miter(circuit.kind, n, circuit.wires, j, row)
    if circuit.kind == "mac":
        x, y = z3.BitVecs("x y", n)
        parts = [z3.ZeroExt(n - 1, z3.Extract(i, i, y)) << i for i in range(n)]
        prove(sum(parts) == y)
        for j, p in enumerate(parts):
            prove(x * p == z3.If(p == 0, 0, x << j))
    report = exhaustive(circuit)
    if report["garbage_bits"]:
        raise ValueError(report)
    return report | dict(z3_rows=len(rows), **circuit.counts())
