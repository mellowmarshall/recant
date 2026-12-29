from hashlib import sha256
from pathlib import Path
import subprocess
from stages import layout

VDD = 3.3
RAMP_NS = 5
WIRE_FF = 16
FEED_OHM = 2
SENSE_OHM = 2
MAX_RESIDUAL_PCT = 0.01


def toolchain(root: Path):
    binary = root / "prefix/usr/bin/ngspice"
    version = subprocess.check_output([binary, "-v"], text=True)
    if "ngspice-45.2 :" not in version:
        raise ValueError(version)
    pdk = root / "pdk/gf180mcuD/models/ngspice"
    names = {
        "design": "8d9721a5bf8f079d3fddbd03339af9a0c84d4feb06db8e06465fbd02c7500508",
        "sm141064": "73fc67d38747d95ce03f3c2ba5f0a25c98f56a293363a9df4c971a3a28a3dcda",
        "smbb000149": "3b0995ba269b6cbc468f34fe977c4d21b0faa2935e02f4b2a5d24f58ea66affe",
    }
    for name, digest in names.items():
        if sha256((pdk / (name + ".ngspice")).read_bytes()).hexdigest() != digest:
            raise ValueError(f"unrecognized GF180MCU model {name}")
    return binary, pdk


def clocks(depth):
    forward = (
        [set(), set(), {0}] + [{j - 1, j} for j in range(1, depth + 1)] + [{depth}]
    )
    return [set()] + forward + forward[-2::-1] + [set(), set()]


def rail(key, z, side):
    return "q" + "_".join(map(str, (*key, z, side)))


def deck(pdk, circuit, words):
    paths, edges, depth = layout(circuit)
    sequence = clocks(depth)
    lines = [
        "* R4LAL complementary two-wire symbols",
        f".include {pdk}/design.ngspice",
        ".param sw_stat_global=0 sw_stat_mismatch=0",
        f".lib {pdk}/sm141064.ngspice typical",
        ".temp 27",
        ".option klu method=trap maxord=2 gmin=1e-14 reltol=2e-4 abstol=1e-10",
        "Vwell well 0 3.3",
    ]
    ports = []
    for k in range(4):
        for side in (0, 1):
            p = f"p{k}{side}"
            ports.append(p)
            live = [
                int(any((j + circuit.phase) % 4 == k for j in step)) ^ side
                for step in sequence
            ]
            knots = " ".join(f"{i * RAMP_NS}n {v * VDD}" for i, v in enumerate(live))
            lines.extend([f"V{p} u{p} 0 PWL({knots})", f"R{p} u{p} {p} {FEED_OHM}"])
    last = len(sequence) - 1
    for side in (0, 1):
        ld = [(0, 1), (5, 1), (6, 0), (last - 4, 0), (last - 3.5, 1)]
        reset = [(0, 1), (1, 1), (2, 0), (last - 2, 0), (last - 1, 1)]
        knots = " ".join(f"{i * RAMP_NS}n {(v ^ side) * VDD}" for i, v in reset)
        lines.append(f"Vrst{side} rst{side} 0 PWL({knots})")
        knots = " ".join(f"{i * RAMP_NS}n {(v ^ side) * VDD}" for i, v in ld)
        lines.append(f"Vld{side} ld{side} 0 PWL({knots})")
    meters = {}

    def tap(node, terminal):
        if node == "0":
            return node
        alias = terminal + node
        if alias not in meters:
            meters[alias] = node
            lines.append(f"R{alias} {node} {alias} {SENSE_OHM}")
        return alias

    def mos(d, g, s, pm=False, weak=False):
        w = (0.28 if weak else 0.5) * (2 if pm else 1)
        body = tap("well", "w" if weak else "b") if pm else "0"
        src = tap(s, "h" if weak else "s")
        drain = tap(d, "k" if weak else "d")
        control = tap(g, "a" if weak else "g")
        model = "pmos" if pm else "nmos"
        lines.append(
            f"M{len(lines)} {drain} {control} {src} {body} {model}_3p3 w={w}u l=.28u ad={w * 0.48:g}p as={w * 0.48:g}p pd={2 * (w + 0.48):g}u ps={2 * (w + 0.48):g}u"
        )

    signals = []
    packed = sum(word << (i * circuit.n) for i, word in enumerate(words))

    def src(key, side):
        parent = paths[key]
        return (
            rail(parent[:3], parent[3], side)
            if parent
            else f"p{(key[0] + circuit.phase) % 4}{side}"
        )

    for key in paths:
        for z in (0, 1):
            for side in (0, 1):
                y = rail(key, z, side)
                signals.append(y)
                lines.append(f".nodeset v({y})={side * VDD}")
                lines.append(f"C{y} {y} 0 {WIRE_FF}f")
                idle = "well" if side else "0"
                mos(y, f"rst{side}", idle, side, True)
                if not key[0]:
                    feed = src(key, side) if z == (packed >> key[1] & 1) else idle
                    for p in (0, 1):
                        mos(y, f"ld{p}", feed, p)
    for left, right, swap in edges:
        for key, other in ((left, right), (right, left)):
            for z in (0, 1):
                for side in (0, 1):
                    y = rail(key, z, side)
                    for p in (0, 1):
                        mos(y, rail(other, z ^ swap, p), src(key, side), p)
                    mos(
                        y,
                        rail(other, 1 ^ z ^ swap, side),
                        "well" if side else "0",
                        side,
                        True,
                    )
    save = [
        f"v({x})"
        for x in dict.fromkeys(
            [*signals, *meters, *meters.values(), *ports, *["u" + p for p in ports]]
        )
    ]
    save.extend(f"i(v{x})" for x in [*ports, "ld0", "ld1", "rst0", "rst1", "well"])
    for start in range(0, len(save), 40):
        lines.append(".save " + " ".join(save[start : start + 40]))
    lines += [
        ".control",
        "set noaskquit",
        "set num_threads=1",
        "set filetype=binary",
        f"tran {RAMP_NS / 20}n {last * RAMP_NS}n 0 {RAMP_NS / 20}n",
        "write wave.raw",
        "quit",
        ".endc",
        ".end",
    ]
    return "\n".join(lines) + "\n", meters, signals, ports
