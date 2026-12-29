from dataclasses import dataclass, asdict
from functools import lru_cache
import random
from circuit import Circuit, Gate, baseline, cuccaro, primitives
from oracle import distribution
from verify import miter
from rewrite import mutate, compact

MODES = (
    "fold",
    "fold",
    "fold",
    "window",
    "window",
    "commute",
    "reorder",
    "cancel",
    "delete",
    "insert",
    "replace",
    "pair",
    "expand",
    "slot",
    "phase",
)
OBJECTIVES = ("gates", "ancilla", "toffoli", "variance_ff2", "J_fj")


@dataclass(frozen=True)
class Genome:
    rows: tuple
    phase: int = 0
    slots: tuple = ()

    def compile(self, kind, n):
        return Circuit(
            kind, n, tuple(g for row in self.rows for g in row), self.phase, self.slots
        )

    def edit(self, mode, inputs, rng):
        rows = list(self.rows)
        phase = self.phase
        slots = set(self.slots)
        j = rng.randrange(len(rows))
        if mode == "phase":
            phase = rng.randrange(4)
        elif mode == "slot":
            pos = rng.randrange(1, sum(len(primitives(row)) for row in rows))
            slots.symmetric_difference_update((pos,))
        else:
            edited = mutate(rows[j], inputs, mode, rng)
            if not edited or edited == rows[j]:
                return self
            rows[j] = compact(edited, inputs)
            length = sum(len(primitives(row)) for row in rows)
            slots = {i for i in slots if i < length}
        return Genome(tuple(rows), phase, tuple(sorted(slots)))


def original(kind, n):
    if kind == "mac":
        return Genome(tuple(tuple(cuccaro(n, j)) for j in range(n)))
    return Genome((baseline(kind, n).gates,))


def decode(record):
    rows = tuple(
        tuple(Gate(g["op"], tuple(g["pins"])) for g in row) for row in record["rows"]
    )
    return Genome(rows, record["phase"], tuple(record["slots"]))


def dominates(a, b):
    return all(a[k] <= b[k] for k in OBJECTIVES) and any(
        a[k] < b[k] for k in OBJECTIVES
    )


def rank(m):
    return tuple(
        m[k] for k in ("J_fj", "toffoli", "gates", "ancilla", "depth", "native")
    )


def discover(kind, n, oracle, budget, seeds):
    start = original(kind, n)
    data = distribution(kind, n)
    inputs = len(data)

    @lru_cache(maxsize=4096)
    def score(genome):
        c = genome.compile(kind, n)
        for j, row in enumerate(genome.rows):
            miter(kind, n, c.wires, j, row)
        return oracle.score(c, data)

    def record(g):
        return asdict(g) | dict(metrics=score(g))

    def trial(seed, control):
        rng = random.Random(seed)
        cells = {}
        valid = {start: score(start)}
        best = start
        accepted = {}
        rejected = 0
        for _ in range(budget):
            parent = (
                start
                if control
                else rng.choice(list(cells.values()))
                if cells and rng.random() < 0.45
                else best
            )
            mode = rng.choice(MODES)
            candidate = parent.edit(mode, inputs, rng)
            if candidate in valid:
                continue
            try:
                m = score(candidate)
            except ValueError:
                rejected += 1
                continue
            accepted[mode] = accepted.get(mode, 0) + 1
            valid[candidate] = m
            key = (
                m["ancilla"],
                m["stages"],
                m["toffoli"] // 2,
                int(m["variance_ff2"] ** 0.5),
            )
            if key not in cells or rank(m) < rank(valid[cells[key]]):
                cells[key] = candidate
            if rank(m) < rank(valid[best]):
                best = candidate
        return dict(
            seed=seed,
            budget=budget,
            random=control,
            rejected=rejected,
            unique=len(valid),
            accepted=accepted,
            cells=len(cells),
            best=record(best),
        ), valid

    trials = []
    pool = {}
    for seed in seeds:
        for control in (False, True):
            summary, valid = trial(seed, control)
            trials.append(summary)
            if not control:
                pool.update(valid)
    best = min(pool, key=lambda g: rank(pool[g]))
    frontier = {}
    for g, m in pool.items():
        key = tuple(m[k] for k in OBJECTIVES)
        if key not in frontier and not any(
            dominates(other, m) for other in pool.values()
        ):
            frontier[key] = record(g)
    return dict(
        kind=kind,
        n=n,
        baseline=record(start),
        best=record(best),
        trials=trials,
        pareto=list(frontier.values()),
    )
