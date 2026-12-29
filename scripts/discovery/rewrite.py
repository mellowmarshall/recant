from itertools import permutations
from functools import lru_cache

from circuit import Gate, index, cx, ccx, execute, primitives


def remap(g, lookup):
    return Gate(g.op, tuple(lookup[p] if p >= 0 else ~lookup[~p] for p in g.pins))


def compact(row, inputs):
    wires = sorted({index(p) for g in row for p in g.pins if index(p) >= inputs})
    table = dict(enumerate(range(inputs)))
    table.update({pin: inputs + i for i, pin in enumerate(wires)})
    return tuple(remap(g, table) for g in row)


def library(n):
    for t in range(n):
        yield Gate("X", (t,))
    for a, b in permutations(range(n), 2):
        for p in (a, ~a):
            yield cx(p, b)
    for a, b, t in permutations(range(n), 3):
        for p in (a, ~a):
            for op in ("F", "P", "Pi"):
                yield Gate(op, (p, b, t))
            if a < b:
                for q in (b, ~b):
                    yield ccx(p, q, t)


@lru_cache(maxsize=4)
def tables(n):
    one = (1 << (1 << n)) - 1
    bits = [sum(((x >> i) & 1) << x for x in range(1 << n)) for i in range(n)]
    singles = {tuple(bits): ()}
    for g in library(n):
        singles[tuple(execute(bits, [g], one))] = (g,)
    return bits, one, singles


def synthesize(window, rng):
    wires = sorted({index(p) for g in window for p in g.pins})
    if len(wires) > 4:
        return window
    bits, one, singles = tables(len(wires))
    local = tuple(remap(g, {p: i for i, p in enumerate(wires)}) for g in window)
    dest = execute(bits, local, one)
    solutions = []
    for suffix in singles.values():
        middle = tuple(execute(dest, [g.inverse() for g in suffix], one))
        if middle in singles:
            pair = singles[middle] + suffix
            if pair != local:
                solutions.append(pair)
    if not solutions:
        return window
    rng.shuffle(solutions)
    best = min(solutions, key=lambda s: (len(primitives(s)), len(s)))
    if execute(bits, best, one) != dest:
        raise ValueError("window mismatch")
    return tuple(remap(g, wires) for g in best)


def fold(row, inputs, rng):
    ops = list(primitives(row))
    choices = []
    for temp in range(inputs, 1 + max(index(p) for g in ops for p in g.pins)):
        uses = [i for i, g in enumerate(ops) if temp in map(index, g.pins)]
        if len(uses) < 3:
            continue
        a, b = uses[0], uses[-1]
        flag = ops[a]
        if flag != ops[b] or flag.op != "CCX" or flag.pins[-1] != temp:
            continue
        u, v, _ = flag.pins
        if any(g.pins[-1] in (index(u), index(v), temp) for g in ops[a + 1 : b]):
            continue
        if all(ops[i].op == "CX" and ops[i].pins[0] == temp for i in uses[1:-1]):
            new = ops.copy()
            for i in uses[1:-1]:
                new[i] = ccx(u, v, new[i].pins[-1])
            del new[b], new[a]
            choices.append(tuple(new))
        for i in uses[1:-1]:
            g = ops[i]
            if g.op != "CCX" or temp not in g.pins[:2]:
                continue
            x, y, t = g.pins
            other = x if y == temp else y
            for s, h in ((u, v), (v, u)):
                for j in range(i + 1, b):
                    if (
                        ops[j].op == "CCX"
                        and set(ops[j].pins[:2]) == {s, ~h}
                        and ops[j].pins[-1] == t
                    ):
                        swapped = ops.copy()
                        swapped[i] = ccx(~other, temp, t)
                        swapped[j] = cx(s, t)
                        choices.append(tuple(swapped))
    return rng.choice(choices) if choices else row


def random_gate(rng, wires):
    op = rng.choice(("X", "CX", "CCX", "P", "Pi", "F"))
    count = {"X": 1, "CX": 2}.get(op, 3)
    pins = rng.sample(range(wires), count)
    for i in range(2 if op == "CCX" else int(op != "X")):
        if rng.getrandbits(1):
            pins[i] = ~pins[i]
    return Gate(op, tuple(pins))


def mutate(row, inputs, mode, rng):
    i = rng.randrange(len(row))
    g = row[i]
    if mode == "fold":
        return fold(row, inputs, rng)
    if mode == "window":
        j = min(i + rng.randint(2, 5), len(row))
        return row[:i] + synthesize(row[i:j], rng) + row[j:]
    if mode == "commute":
        j = min(len(row) - 1, i + 1)
        other = row[j]
        if (
            not set(g.targets).intersection(map(index, other.pins))
            and not set(other.targets).intersection(map(index, g.pins))
            or g.targets == other.targets
            and len(g.targets) == 1
        ):
            return row[:i] + (other, g) + row[j + 1 :] if j != i else row
    if mode == "reorder" and g.op == "CCX":
        a, b, t = g.pins
        return row[:i] + (ccx(b, a, t),) + row[i + 1 :]
    if mode == "expand" and g.op == "CCX":
        a, b, t = g.pins
        return row[:i] + (cx(a, t), ccx(a, ~b, t)) + row[i + 1 :]
    if mode == "cancel":
        for k in range(len(row) - 1):
            if row[k].inverse() == row[k + 1]:
                return row[:k] + row[k + 2 :]
    if mode == "delete":
        return row[:i] + row[i + 1 :]
    if mode in ("insert", "pair", "replace"):
        op = random_gate(
            rng, max(inputs, 1 + max(index(p) for g in row for p in g.pins)) + 1
        )
        return (
            row[:i]
            + ((op, op.inverse()) if mode == "pair" else (op,))
            + row[i + int(mode == "replace") :]
        )
    return row
