from dataclasses import dataclass


def index(pin):
    return pin if pin >= 0 else ~pin


@dataclass(frozen=True, order=True)
class Gate:
    op: str
    pins: tuple[int, ...]

    def __post_init__(self):
        n = {"X": 1, "CX": 2, "CCX": 3, "F": 3, "P": 3, "Pi": 3}[self.op]
        if len(self.pins) != n or len(set(map(index, self.pins))) != n:
            raise ValueError(self)
        if min(self.targets) < 0:
            raise ValueError(self)

    @property
    def targets(self):
        return self.pins[-2:] if self.op in ("F", "P", "Pi") else self.pins[-1:]

    def inverse(self):
        return Gate({"P": "Pi", "Pi": "P"}.get(self.op, self.op), self.pins)

    def expand(self):
        if self.op in ("X", "CX", "CCX"):
            return (self,)
        a, b, c = self.pins
        if self.op == "F":
            edge = cx(b, c)
            return (edge, ccx(a, c, b), edge)
        pair = (ccx(a, b, c), cx(a, b))
        return pair[::-1] if self.op == "Pi" else pair


def cx(a, b):
    return Gate("CX", (a, b))


def ccx(a, b, c):
    return Gate("CCX", (a, b, c))


def primitives(gates):
    return tuple(g for op in gates for g in op.expand())


@dataclass(frozen=True)
class Circuit:
    kind: str
    n: int
    gates: tuple[Gate, ...]
    phase: int = 0
    slots: tuple[int, ...] = ()

    @property
    def inputs(self):
        return self.n * (3 if self.kind == "mac" else 2)

    @property
    def wires(self):
        return max([self.inputs] + [1 + index(i) for g in self.gates for i in g.pins])

    def counts(self):
        depth = [0] * self.wires
        gates = primitives(self.gates)
        for g in gates:
            active = list(map(index, g.pins))
            layer = 1 + max(depth[i] for i in active)
            for i in active:
                depth[i] = layer
        return dict(
            gates=len(gates),
            native=len(self.gates),
            toffoli=sum(g.op == "CCX" for g in gates),
            ancilla=self.wires - self.inputs,
            depth=max(depth),
        )


def cuccaro(n, j):
    m = n - j
    a = [3 * n + i for i in range(m)]
    b = [2 * n + j + i for i in range(m)]
    carry = [4 * n] + a
    if m == 1:
        return [ccx(0, n + j, b[0])]
    products = [ccx(i, n + j, a[i]) for i in range(m)]
    maj, uma = [], []
    for i in range(m - 1):
        u, v, w = a[i], b[i], carry[i]
        maj += [cx(u, v), cx(u, w), ccx(w, v, u)]
        uma = [ccx(w, v, u), cx(u, w), cx(w, v)] + uma
    last = [cx(a[-1], b[-1]), cx(carry[m - 1], b[-1])]
    return products + maj + last + uma + products[::-1]


def baseline(kind, n):
    if kind == "mac":
        gates = [g for j in range(n) for g in cuccaro(n, j)]
    elif kind == "relu":
        gates = [ccx(i, ~(n - 1), n + i) for i in range(n - 1)]
    elif kind == "clamp":
        sign, high = ~(n - 1), n - 2
        flag = ccx(sign, ~high, 2 * n)
        gates = [flag] + [ccx(i, 2 * n, n + i) for i in range(n - 2)]
        gates += [ccx(sign, high, n + i) for i in range(n - 2)] + [flag]
    else:
        raise ValueError(kind)
    return Circuit(kind, n, tuple(gates))


def reference(kind, n, words, inverse=False):
    if kind == "mac":
        x, y, c = words
        return x, y, (c + (-1 if inverse else 1) * x * y) % (1 << n)
    x, y = words
    limit = (1 << (n - (2 if kind == "clamp" else 1))) - 1
    return x, y ^ (min(x, limit) if x < (1 << (n - 1)) else 0)


def execute(bits, gates, one):
    state = list(bits)
    for g in primitives(gates):
        enabled = one
        for c in g.pins[:-1]:
            enabled = enabled & (state[index(c)] ^ (one if c < 0 else 0))
        state[g.pins[-1]] = state[g.pins[-1]] ^ enabled
    return state
