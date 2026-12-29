from collections import Counter

PINS = {"M": 4, "R": 2, "C": 2, "L": 2, "D": 2, "V": 2, "B": 2, "S": 4, "K": 0}
PILOT_INTERFACE = {
    "0",
    "osc",
    "launch",
    "sboot",
    "ld",
    "ldb",
    "init",
    "initb",
    "rcld",
    "rcinit",
    "d0",
    "d1",
    "d2",
    "d3",
}
CORE_INTERFACE = {"0", "vdd", "ld", "ldb", "lf0", "lf1", "lf2", "lf3"}


class CollisionError(ValueError):
    pass


def nodes(line):
    toks = line.split()
    kind = toks[0][0].upper()
    if kind == "X":
        plain = [t for t in toks[1:] if "=" not in t]
        return set(n.lower() for n in plain[:-1])
    return set(n.lower() for n in toks[1 : 1 + PINS[kind]])


def elements(lines):
    return [line for line in lines if line and line[0].upper() in "MRCLDVBSKX"]


def check(lines, blocks):
    names = Counter(line.split()[0].lower() for line in elements(lines))
    repeated = sorted(name for name, count in names.items() if count > 1)
    if repeated:
        raise CollisionError(f"repeated element names: {repeated[:8]}")
    for label, (start, stop, interface) in blocks.items():
        inside = (
            set().union(*(nodes(line) for line in elements(lines[start:stop])))
            - interface
        )
        outside = set().union(
            *(nodes(line) for line in elements(lines[:start] + lines[stop:]))
        )
        shared = sorted(inside & outside)
        if shared:
            raise CollisionError(f"{label} private nodes used outside: {shared[:8]}")
