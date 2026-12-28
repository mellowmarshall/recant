from collections import defaultdict
from dataclasses import dataclass
from hashlib import sha256
from math import pi
import re

from extract import geometry


TRACK8_PHASE_LOAD_F = (2589e-15, 2219e-15, 2261e-15, 1918e-15)


@dataclass
class Circuit:
    process: str
    vdd: float
    hz: float
    orbit: int
    fets: list
    caps: list
    resistance: list
    signals: list
    memory: dict | None = None
    seeds: tuple = ()

    def trim_clocks(self):
        if self.orbit != 12:
            raise ValueError("trim requires the extracted Track 8 row")
        target = max(TRACK8_PHASE_LOAD_F)
        trim = [target - c for c in TRACK8_PHASE_LOAD_F]
        self.caps.extend((f"s{k}", "0", c) for k, c in enumerate(trim) if c > 0)
        return trim

    @property
    def models(self):
        return sorted({m for _, _, _, m in self.fets})

    @property
    def nodes(self):
        return [
            "0",
            "vdd",
            "ld",
            "ldb",
            *[f"p{k}" for k in range(4)],
            *[f"y{k}" for k in range(4)],
            *[f"s{k}" for k in range(4)],
            *self.signals,
        ]

    def initial(self):
        rails = [self.vdd * f for f in (0.5, 0.0, 0.5, 1.0)]
        launch = {d: s for d, g, s, _ in self.fets if g == "ld"}
        launch.update(self.memory or {})
        v = dict(
            zip(
                self.nodes,
                [
                    0.0,
                    self.vdd,
                    0.0,
                    self.vdd,
                    *rails,
                    -self.vdd / 2,
                    0.0,
                    self.vdd / 2,
                    0.0,
                    *rails,
                ],
            )
        )
        return [
            v.get(name, v[launch[name]] if name in launch else 0.0)
            for name in self.nodes
        ]


def fredkin(process, seed):
    def exchange(bits, control):
        a, b, c = bits
        if not bits[control]:
            return bits
        return (a, c, b) if control == 0 else (c, b, a)

    def node(stage, bit, ctrl, value):
        return f"x{stage}b{bit}c{ctrl}z{value}h"

    def opposite(name):
        return name[:-2] + ("0h" if name.endswith("1h") else "1h")

    bits = tuple(map(int, f"{seed:03b}"))
    middle = exchange(bits, 1)
    prev = exchange(middle, 0)
    words = (bits, prev, middle, middle)
    neighbors = defaultdict(list)
    feeds = {}
    initial = {}
    for stage, ctrl in [(1, 0), (3, 1)]:
        for bit in range(3):
            for branch in [0] if ctrl == bit else [1, 2]:
                for z in range(2):
                    src = node(stage, bit, branch, z)
                    feeds[src] = (
                        node(stage, ctrl, 0, branch - 1) if branch else f"s{stage}"
                    )
                    active = not branch or words[stage][ctrl] == branch - 1
                    initial[src] = active and words[stage][bit] == z
                    other = 3 - ctrl - bit if branch == 2 else bit
                    for j, b in [(stage - 1, bit), ((stage + 1) % 4, other)]:
                        dst = node(j, b, 0, z)
                        feeds[dst] = f"s{j}"
                        initial[dst] = words[j][b] == z
                        neighbors[src].append(dst)
                        neighbors[dst].append(src)
    fets = []
    gf = process == "gf180"
    drive = geometry("n", 0.5, process)
    keep = geometry("n", 0.28, process)
    restore = geometry("p", 1.0, process)
    for d, s in feeds.items():
        for g in neighbors[d]:
            fets.extend([(d, g, s, drive), (d, opposite(g), "0", keep)])
        launch = "s" + d[1] if initial[d] else "0"
        fets.extend(
            [
                (d, opposite(d), "0", keep),
                (d, opposite(d), s, restore),
                (d, "ld", launch, drive),
                (d, "ldb", launch, restore),
            ]
        )
    caps = [(d, "0", 5e-15 if gf else 0.5e-15) for d in feeds]
    return Circuit(
        process,
        1.9 if gf else 0.7,
        1e6 if gf else 1e9,
        1 if bits == prev else 3,
        fets,
        caps,
        [2.6] * 4,
        sorted(feeds),
        seeds=(seed,),
    )


def array(process, seeds):
    if (
        not seeds
        or len(set(seeds)) != len(seeds)
        or any(i not in range(8) for i in seeds)
    ):
        raise ValueError("use distinct three-bit words")
    tile = fredkin(process, seeds[0])
    for seed in seeds[1:]:
        other = fredkin(process, seed)

        def net(n):
            return f"{n}_w{seed}" if n.startswith("x") else n

        tile.fets.extend((net(d), net(g), net(s), m) for d, g, s, m in other.fets)
        tile.caps.extend((net(a), net(b), c) for a, b, c in other.caps)
        tile.signals.extend(map(net, other.signals))
        tile.orbit = max(tile.orbit, other.orbit)
    tile.seeds = seeds
    return tile


def row_elements(lines):
    fets, caps, resistance = [], [], []
    directives = {".include", ".param", ".lib", ".temp", ".option", ".save", ".end"}
    control = False
    for number, line in enumerate(lines, 1):
        line = line.lower().replace("_int", "").strip()
        if not line or line.startswith("*"):
            continue
        parts = line.split()
        key = parts[0]
        if key == ".control" and not control:
            control = True
        elif key == ".endc" and control:
            control = False
        elif control:
            if key not in {"set", "tran", "write", "quit"}:
                raise ValueError(f"unsupported control command at line {number}: {key}")
        elif key in directives or re.fullmatch(r"v(vdd|ld|ldb)|[bv]p[0-3]", key):
            continue
        elif re.fullmatch(r"mcore[0-9]+_", key):
            _, d, g, s, bulk, model, *params = parts
            if (
                model not in {"nmos_3p3", "pmos_3p3"}
                or bulk != ("0" if model[0] == "n" else "vdd")
                or len(params) != 7
                or params[-1] != "m=1"
            ):
                raise ValueError(line)
            fets.append((d, g, s, " ".join([model, *params[:-1]])))
        elif key.startswith(("cg_", "cc_")):
            _, a, b, value = parts
            if not value.endswith("f"):
                raise ValueError(line)
            caps.append((a, b, float(value[:-1]) * 1e-15))
        elif re.fullmatch(r"r_clk_s[0-3]", key):
            k = len(resistance)
            if parts[:-1] != [f"r_clk_s{k}", f"p{k}", f"s{k}"]:
                raise ValueError(f"unexpected clock resistor at line {number}")
            resistance.append(float(parts[-1]))
        else:
            raise ValueError(
                f"unsupported SPICE element or directive at line {number}: {key}"
            )
    if control or len(fets) != 2304 or len(caps) != 5697 or len(resistance) != 4:
        raise ValueError("incomplete PEX row")
    return fets, caps, resistance


def extracted_row(path):
    source = path.read_bytes()
    fets, caps, resistance = row_elements(source.decode().splitlines())
    if (
        sha256(source).hexdigest()
        != "8900142b1ac08b2d5289a0df6d694e0970483401c6f9bfddaa658de4ee1b43cc"
    ):
        raise ValueError("expected Track 8 TT_190V_1M_SeedA_312_p4.cir")
    return Circuit(
        "gf180", 1.9, 1e6, 12, fets, caps, resistance, sorted({d for d, *_ in fets})
    )


@dataclass
class Tank:
    capacitance: float
    inductance: float
    impedance: float
    loss: float
    gain: float
    lock: float
    amplitude: float

    @classmethod
    def design(cls, cell, copies):
        pad = 4e-12
        load = (
            max(TRACK8_PHASE_LOAD_F) if cell.orbit == 12 else len(cell.seeds) * 71e-15
        )
        nominal = pad + copies * (load + (96e-15 if cell.memory else 0))
        w = 2 * pi * cell.hz
        return cls(
            pad,
            1 / (w**2 * nominal),
            1 / (w * nominal),
            1 / 80,
            0.25,
            0.10,
            cell.vdd * 0.5,
        )

    def values(self):
        return [
            self.capacitance,
            self.inductance,
            self.impedance,
            self.loss,
            self.gain,
            self.lock,
            self.amplitude,
        ]
