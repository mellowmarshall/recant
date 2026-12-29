import hashlib
import re
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np

CORNERS = {"TT": ("typical", 27), "SS": ("ss", -40), "FF": ("ff", 125)}


@dataclass(frozen=True)
class Paths:
    artifacts: Path
    ngspice: Path
    pdk: Path
    out: Path

    @classmethod
    def add_arguments(cls, parser):
        for name in ("artifacts", "ngspice", "pdk", "out"):
            parser.add_argument(f"--{name}", type=Path, required=True)

    @classmethod
    def from_args(cls, args):
        args.out.mkdir(parents=True, exist_ok=True)
        return cls(args.artifacts, args.ngspice, args.pdk, args.out)


def model_header(paths, corner, temp=None):
    section, nominal = CORNERS[corner]
    suffix = {"TT": "typical", "SS": "ss", "FF": "ff"}[corner]
    lib = paths.pdk / "sm141064.ngspice"
    return [
        f".include {paths.pdk / 'design.ngspice'}",
        ".param sw_stat_global=0 sw_stat_mismatch=0",
        f".lib {lib} {section}",
        f".lib {lib} diode_{suffix}",
        f".lib {lib} bjt_{suffix}",
        f".lib {lib} mimcap_{suffix}",
        f".temp {nominal if temp is None else temp}",
    ]


@dataclass
class Netlist:
    lines: list = field(default_factory=list)
    resistors: list = field(default_factory=list)
    capacitors: list = field(default_factory=list)
    inductors: dict = field(default_factory=dict)
    mutuals: list = field(default_factory=list)
    sources: list = field(default_factory=list)
    drivers: list = field(default_factory=list)
    ports: list = field(default_factory=list)
    nonlinear: list = field(default_factory=list)
    extra_saves: set = field(default_factory=set)
    blocks: dict = field(default_factory=dict)

    def raw(self, *lines):
        self.lines.extend(lines)

    def r(self, name, a, b, ohm, group):
        self.lines.append(f"R{name} {a} {b} {ohm:.9g}")
        self.resistors.append((a, b, ohm, group))

    def c(self, name, a, b, farad, group):
        self.lines.append(f"C{name} {a} {b} {farad:.9g}")
        self.capacitors.append((a, b, farad, group))

    def inductor(self, name, a, b, henry, group):
        self.lines.append(f"L{name} {a} {b} {henry:.9g}")
        self.inductors[name.lower()] = (a, b, henry, group)

    def k(self, name, la, lb, coupling, group):
        self.lines.append(f"K{name} L{la} L{lb} {coupling:.9g}")
        ha = self.inductors[la.lower()][2]
        hb = self.inductors[lb.lower()][2]
        self.mutuals.append(
            (la.lower(), lb.lower(), coupling * (ha * hb) ** 0.5, group)
        )

    def source(self, name, a, b, spec, group):
        self.lines.append(f"V{name} {a} {b} {spec}")
        self.sources.append((name.lower(), a, b, group))

    def driven(self, name, a, b, expr, group):
        self.lines.append(f"B{name} {name}x {b} V={expr}")
        self.lines.append(f"V{name} {name}x {a} 0")
        self.drivers.append((name.lower(), a, b, group))

    def port(self, name, a, b, group):
        self.lines.append(f"V{name} {a} {b} 0")
        self.ports.append((name.lower(), a, group))

    def conductance(self, name, a, b, expr, group):
        self.lines.append(f"V{name}m {a} {name}x 0")
        self.lines.append(f"B{name} {name}x {b} I={expr}")
        self.nonlinear.append((f"{name.lower()}m", a, b, group))

    def meter(self, name, a, inner, b, group):
        self.lines.append(f"V{name}m {a} {inner} 0")
        self.nonlinear.append((f"{name.lower()}m", a, b, group))

    def private(self, label, lines, interface):
        self.blocks[label] = (len(self.lines), len(self.lines) + len(lines), interface)
        self.lines.extend(lines)

    def save(self, *names):
        self.extra_saves.update(n.lower() for n in names)

    def saves(self):
        nodes, currents = set(), set()
        for a, b, _, _ in self.resistors + self.capacitors:
            nodes.update((a, b))
        for name, (a, b, _, _) in self.inductors.items():
            currents.add(f"i(l{name})")
            nodes.update((a, b))
        for name, a, b, _ in self.sources + self.drivers + self.nonlinear:
            currents.add(f"i(v{name})")
            nodes.update((a, b))
        for name, a, _ in self.ports:
            currents.add(f"i(v{name})")
            nodes.add(a)
        nodes.update(self.extra_saves)
        nodes.discard("0")
        return sorted(f"v({n.lower()})" for n in nodes) + sorted(currents)


class SpiceError(RuntimeError):
    pass


class StepError(SpiceError):
    pass


def run_deck(paths, tag, header, lines, saves, control, timeout=1500, options=""):
    deck_path, raw_path = paths.out / f"{tag}.cir", paths.out / f"{tag}.raw"
    deck = "\n".join(
        [
            f"* {tag}",
            *header,
            f".option klu {options}",
            *lines,
            ".save " + " ".join(saves),
        ]
        + [
            ".control",
            "set noaskquit",
            "set num_threads=1",
            "set numdgt=15",
            *control,
            "rusage all",
        ]
        + ["set filetype=binary", f"write {raw_path}", "quit", ".endc", ".end", ""]
    )
    if re.search(r"(?im)^\s*\.(ic|nodeset)|\buic\b", deck):
        raise SpiceError("forced initial conditions are not allowed")
    deck_path.write_text(deck)
    raw_path.unlink(missing_ok=True)
    start = time.monotonic()
    log_path = deck_path.with_suffix(".log")
    with log_path.open("wb") as log:
        try:
            done = subprocess.run(
                ["nice", "-n", "19", str(paths.ngspice), "-n", "-b", str(deck_path)],
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=timeout,
            )
        except subprocess.TimeoutExpired:
            raise StepError(f"{tag}: no result after {timeout} s") from None
    text = log_path.read_text(errors="replace")
    if done.returncode or not raw_path.exists() or "ngspice-45.2 done" not in text:
        raise SpiceError(f"{tag}: rc={done.returncode} {text[-900:]}")
    if re.search(r"run simulation\(s\) aborted|Timestep too small", text):
        cause = re.search(r"Timestep too small[^\n]*", text)
        raise StepError(f"{tag}: {cause[0] if cause else 'aborted'}")
    data = read_raw(raw_path)
    raw_path.unlink(missing_ok=True)
    meta = {
        "tag": tag,
        "wall_s": round(time.monotonic() - start, 1),
        "points": int(len(next(iter(data.values())))),
        "deck_sha256": hashlib.sha256(deck.encode()).hexdigest(),
        "klu": "Using KLU" in text,
    }
    return data, meta


def read_raw(path):
    blob = path.read_bytes()
    mark = blob.index(b"Binary:\n")
    head = blob[:mark].decode("ascii", errors="replace")
    is_complex = re.search(r"Flags:.*complex", head) is not None
    names = [
        row.split()[1].lower()
        for row in head.split("Variables:\n", 1)[1].splitlines()
        if row.strip()
    ]
    kind = "<c16" if is_complex else "<f8"
    table = (
        np.frombuffer(blob, dtype=kind, offset=mark + 8)
        .reshape(-1, len(names))
        .T.copy()
    )
    if not np.isfinite(table).all():
        raise SpiceError(f"non-finite samples in {path.name}")
    return {(n[2:-1] if n.startswith("v(") else n): col for n, col in zip(names, table)}


class Trace:
    def __init__(self, data):
        self.data = data
        self.t = data["time"]
        self.zero = np.zeros_like(self.t)

    def v(self, node):
        return self.zero if node == "0" else self.data[node.lower()]

    def i(self, name):
        return self.data[f"i({name.lower()})"]

    def at(self, wave, when):
        return np.interp(when, self.t, wave)

    def window(self, wave, a, b):
        lo, hi = np.searchsorted(self.t, [a, b])
        return np.r_[self.at(wave, a), wave[lo:hi], self.at(wave, b)]

    def grid(self, a, b):
        lo, hi = np.searchsorted(self.t, [a, b])
        return np.r_[a, self.t[lo:hi], b]

    def work(self, volt, amp, a, b):
        x, y, t = self.window(volt, a, b), self.window(amp, a, b), self.grid(a, b)
        return float(np.sum(0.25 * (x[1:] + x[:-1]) * (y[1:] + y[:-1]) * np.diff(t)))

    def integral(self, wave, a, b):
        return float(np.trapezoid(self.window(wave, a, b), self.grid(a, b)))

    def crossings(self, wave, level, rising=True, after=0.0):
        above = wave >= level
        flip = (~above[:-1] & above[1:]) if rising else (above[:-1] & ~above[1:])
        i = np.flatnonzero(flip)
        t = self.t[i] + (self.t[i + 1] - self.t[i]) * (level - wave[i]) / (
            wave[i + 1] - wave[i]
        )
        return t[t >= after]


def ledger(net, trace, a, b):
    source, loss, stored, ports = {}, {}, {}, {}

    def add(book, group, joule):
        book[group] = book.get(group, 0.0) + joule

    for name, p, m, group in net.sources:
        add(
            source,
            group,
            -trace.work(trace.v(p) - trace.v(m), trace.i(f"v{name}"), a, b),
        )
    for name, p, m, group in net.drivers:
        add(
            source,
            group,
            trace.work(trace.v(p) - trace.v(m), trace.i(f"v{name}"), a, b),
        )
    for name, node, group in net.ports:
        add(ports, group, trace.work(trace.v(node), trace.i(f"v{name}"), a, b))
    for name, p, m, group in net.nonlinear:
        add(loss, group, trace.work(trace.v(p) - trace.v(m), trace.i(f"v{name}"), a, b))
    for p, m, ohm, group in net.resistors:
        drop = trace.v(p) - trace.v(m)
        add(loss, group, trace.work(drop, drop / ohm, a, b))
    for p, m, farad, group in net.capacitors:
        u0, u1 = trace.at(trace.v(p) - trace.v(m), np.array([a, b]))
        add(stored, group, 0.5 * farad * (u1 - u0) * (u1 + u0))
    ends = {n: trace.at(trace.i(f"l{n}"), np.array([a, b])) for n in net.inductors}
    for name, (_, _, henry, group) in net.inductors.items():
        i0, i1 = ends[name]
        add(stored, group, 0.5 * henry * (i1 - i0) * (i1 + i0))
    for la, lb, mutual, group in net.mutuals:
        add(
            stored,
            group,
            mutual * (ends[la][1] * ends[lb][1] - ends[la][0] * ends[lb][0]),
        )
    supplied = sum(source.values())
    dissipated = sum(loss.values()) + sum(ports.values())
    used = dissipated + sum(stored.values())
    scale = max(abs(supplied), 1e-30)
    return {
        "source_J": source,
        "loss_J": loss,
        "stored_J": stored,
        "tank_delta_J": (
            stored["coil_field"] + stored.get("board_trim", 0.0)
            if "coil_field" in stored
            else None
        ),
        "dissipated_J": dissipated,
        "ports_J": ports,
        "supplied_J": supplied,
        "used_J": used,
        "residual_pct": 100.0 * abs(supplied - used) / scale,
    }
