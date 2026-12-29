from collections import Counter
from circuit import index, primitives


def groups(circuit):
    active = []
    sources = set()
    targets = set()
    for pos, g in enumerate(primitives(circuit.gates)):
        t = g.pins[-1]
        controls = set(map(index, g.pins[:-1]))
        if active and (
            pos in circuit.slots
            or t in sources | targets
            or controls & targets
            or not compatible(active + [g])
        ):
            yield tuple(active)
            active, sources, targets = [], set(), set()
        active.append(g)
        sources.update(controls)
        targets.add(t)
    if active:
        yield tuple(active)


def compatible(gates):
    try:
        bank(gates)
        return True
    except ValueError:
        return False


def bank(active):
    fan = Counter(index(p) for g in active for p in g.pins[:-1])
    roots = set()
    split = {}
    flips = {}
    for g in active:
        c = g.pins[:-1]
        t = g.pins[-1]
        if not c:
            flips[t] = 0
        elif len(c) == 1:
            a = index(c[0])
            split[t] = [(a, None, 0), (a, None, 1)]
            flips[t] = int(c[0] >= 0)
        else:
            a, b = sorted(c, key=lambda p: -fan[index(p)])
            u, v = index(a), index(b)
            if u in split or v in roots or (v in split and split[v][0][0] != u):
                raise ValueError("conflicting control tree")
            roots.add(u)
            split[v] = [(u, 0, 0), (u, 0, 1)]
            split[t] = [(u, 0, int(a < 0)), (v, int(a >= 0), 0), (v, int(a >= 0), 1)]
            flips[t] = 1 + int(b >= 0)
    for t, group in list(split.items()):
        a, k, _ = group[0]
        if k is None:
            prior = len(split.get(a, [None]))
            split[t] = [(a, i, z) for z in (0, 1) for i in range(prior)]
            selected = flips.pop(t)
            flips[t] = tuple(j for j, (_, _, z) in enumerate(split[t]) if z == selected)
    return split, flips


def layout(circuit):
    banks = list(map(bank, groups(circuit)))
    paths = {}
    edges = []
    for k, (split, flips) in enumerate(banks):
        j = 2 * k + 1
        for bit in range(circuit.wires):
            for stage in (j - 1, j + 1):
                paths[stage, bit, 0] = None
            for branch, parent in enumerate(split.get(bit, [None])):
                key = j, bit, branch
                paths[key] = (j, *parent) if parent else None
                flip = flips.get(bit, -1)
                swapped = branch in flip if isinstance(flip, tuple) else branch == flip
                edges.append((key, (j - 1, bit, 0), False))
                edges.append((key, (j + 1, bit, 0), swapped))
    return paths, edges, 2 * len(banks)
