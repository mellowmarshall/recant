import json
import re

from .isolation import CORE_INTERFACE

WEIGHTS = (1, -1, 1)
SEED = ((3, 0), (1, 0), (2, 0))
CELL = "R4LAL_MAC_ROW_HIER_V3"
ROW_DIR = "track8-abutted-hier"
PILOT_DECK = "track4-candc-expand/postTrim0q250.cir"
HTREE = "moonshot2-gf180-shuttle-top/HTREE_5LM9K_SHIELDED_pex.json"
SLOTS_PER_ROW = 3


def run_dot(n, weights=WEIGHTS, seed=SEED):
    x, a = map(list, zip(*seed))
    for _ in range(abs(n)):
        if n < 0:
            a = a[1:] + a[:1]
        a = [(v + (-1 if n < 0 else 1) * w * u) % 16 for v, w, u in zip(a, weights, x)]
        if n > 0:
            a = a[-1:] + a[:-1]
    return tuple(zip(x, a))


def joined_lines(text):
    out = []
    for line in text.splitlines():
        if line.startswith("+") and out:
            out[-1] += " " + line[1:].strip()
        else:
            out.append(line.strip())
    return out


def finger_groups(rows):
    groups = {}
    for row in rows:
        base = re.sub(r"_f\d+$", "", row[2])
        group = groups.setdefault(base, {"rows": [], "width": 0.0})
        group["rows"].append(row)
        group["width"] = round(group["width"] + row[8], 4)
    return groups


def subcell_offsets(lines):
    offsets, inside, pending = {}, False, None
    for line in lines:
        upper = line.upper()
        if upper.startswith(".SUBCKT "):
            inside = line.split()[1] == CELL
        elif upper.startswith(".ENDS"):
            inside = False
        elif inside:
            hit = re.match(
                r"\*\s+cell instance\s+\S+\s+\S+\s+\S+\s+([-\d.]+),([-\d.]+)", line
            )
            if hit:
                pending = (float(hit[1]), float(hit[2]))
            elif line.startswith("X") and pending:
                offsets[line.split()[-1]] = pending
                pending = None
    if len(offsets) != 3:
        raise ValueError(f"expected 3 PE subcells, found {sorted(offsets)}")
    return offsets


def load_core(artifacts):
    folder = artifacts / ROW_DIR
    spec = json.loads((folder / f"spec_{CELL}.json").read_text())
    pex = json.loads((folder / f"{CELL}_pex.json").read_text())
    groups = finger_groups(spec["device_coords"])
    left = {base: len(group["rows"]) for base, group in groups.items()}
    index = {}
    for base, group in groups.items():
        for row in group["rows"]:
            index.setdefault((round(row[0], 1), round(row[1], 1)), []).append(
                (base, row)
            )
    lines = joined_lines((folder / f"{CELL}_lvs_ext.cir").read_text())
    offsets = subcell_offsets(lines)
    rename = {"VSS": "0", "VDD": "vdd"}
    devices, cell, spot = [], None, None
    for line in lines:
        upper = line.upper()
        if upper.startswith(".SUBCKT "):
            cell, spot = line.split()[1], None
        elif upper.startswith(".ENDS"):
            cell = None
        elif cell in offsets:
            hit = re.match(
                r"\*\s+device instance\s+\S+\s+\S+\s+\S+\s+([-\d.]+),([-\d.]+)", line
            )
            if hit:
                spot = (
                    offsets[cell][0] + float(hit[1]),
                    offsets[cell][1] + float(hit[2]),
                )
            elif line.startswith("M") and spot:
                toks = line.split()
                size = dict(t.split("=", 1) for t in toks[6:] if "=" in t)
                base = nearest(index, left, spot, toks[5].lower())
                group = groups[base]
                if abs(float(size["W"].rstrip("Uu")) - group["width"]) < 1e-2:
                    left[base], name = 0, base
                else:
                    left[base] -= 1
                    name = f"{base}_i{left[base]}"
                pins = [rename.get(p, p) for p in group["rows"][0][3:7]]
                devices.append(
                    (
                        name,
                        *pins,
                        toks[5].lower(),
                        {k: size[k] for k in ("W", "L", "AS", "AD", "PS", "PD")},
                    )
                )
                spot = None
    if any(left.values()):
        raise ValueError(f"unmatched fingers: {sum(left.values())}")
    return devices, pex


def nearest(index, left, spot, model):
    best = None
    kx, ky = round(spot[0], 1), round(spot[1], 1)
    for dx in (-0.1, 0.0, 0.1):
        for dy in (-0.1, 0.0, 0.1):
            for base, row in index.get((round(kx + dx, 1), round(ky + dy, 1)), []):
                ex, ey = abs(row[0] - spot[0]), abs(row[1] - spot[1])
                if (
                    left[base] > 0
                    and row[7].lower() == model
                    and ex < 0.06
                    and ey < 0.06
                ):
                    if best is None or ex + ey < best[0]:
                        best = (ex + ey, base)
    if best is None:
        raise ValueError(f"no layout match at {spot} for {model}")
    return best[1]


def zero_load_sources(devices):
    loads = {d for _, d, g, *_ in devices if g in ("ld", "ldb")}
    sources = {}
    for phase in range(4):
        for bit in range(18):
            prefix = f"x{phase}b{bit:02d}"
            direct = prefix + "c0z0h"
            zero = direct if direct in loads else prefix + "c1z0h"
            if zero not in loads:
                raise ValueError(f"missing zero load switch for {prefix}")
            sources[zero] = f"s{phase}"
    return sources


def emit_core(net, core, rows, leaves, stimulus="active"):
    devices, pex = core
    if stimulus not in ("active", "all_zero"):
        raise ValueError(f"unknown stimulus {stimulus}")
    zero = zero_load_sources(devices) if stimulus == "all_zero" else None
    clocks = {f"s{k}": f"s{k}_int" for k in range(4)}

    def node(name):
        return clocks.get(name, name)

    lines = []
    for k in range(4):
        lines.append(
            f"Rclk{k} {leaves[k]} s{k}_int {pex['r_net_ohm'][f's{k}'] / rows:.6e}"
        )
    for name, d, g, s, b, model, size in devices:
        if zero is not None and g in ("ld", "ldb"):
            s = zero.get(d, "0")
        dims = " ".join(f"{k}={v}" for k, v in size.items())
        lines.append(
            f"{name}_c {node(d)} {node(g)} {node(s)} {node(b)} {model} {dims} m={rows}"
        )
    for name, cap in sorted(pex["c_gnd_ff"].items()):
        if cap > 1e-6:
            lines.append(f"Cg_{name} {node(name)} 0 {cap * rows:.6f}f")
    for i, (pair, cap) in enumerate(sorted(pex["c_coup_ff"].items())):
        if cap > 1e-6:
            a, b = pair.split("|")
            lines.append(f"Cc_{i} {node(a)} {node(b)} {cap * rows:.6f}f")
    net.private("core", lines, CORE_INTERFACE)
    for bit in range(18):
        net.save(f"x0b{bit:02d}c0z0h", f"x0b{bit:02d}c0z1h")


def emit_htree(net, artifacts, roots, leaves):
    pex = json.loads((artifacts / HTREE).read_text())
    ohm = pex["r_eff_parallel_ohm"]
    for k in range(4):
        total, mid = pex["c_gnd_ff"][f"s{k}"], f"tm{k}"
        net.raw(
            f"Rtr{k}a {roots[k]} {mid} {ohm / 2:.6g}",
            f"Rtr{k}b {mid} {leaves[k]} {ohm / 2:.6g}",
        )
        for part, (spot, share) in enumerate(
            ((roots[k], 0.25), (mid, 0.5), (leaves[k], 0.25))
        ):
            net.raw(f"Ctr{k}{part} {spot} 0 {total * share:.6g}f")
    for pair, cap in pex["c_coup_tot_ff"].items():
        a, b = (int(name[1]) for name in pair.split("|"))
        net.raw(f"Ctx{a}{b} tm{a} tm{b} {cap:.6g}f")


def load_pilot(artifacts):
    out, active = [], False
    for line in (artifacts / PILOT_DECK).read_text().splitlines():
        if line.startswith("C_u0b0h "):
            active = True
        if line.startswith("Vact0 "):
            break
        if active:
            out.append(line)
    if len(out) < 100:
        raise ValueError("pilot netlist is incomplete")
    return out


def scaled_pilot(lines, pump, release):
    out = []
    for line in lines:
        if line.startswith(("Mpa", "Mpb", "Mpc")):
            line = re.sub(r"\bm=\d+\b", f"m={pump}", line)
        elif line.startswith(("Mna", "Mnb", "Mnc")):
            line = re.sub(r"\bm=\d+\b", f"m={max(2, round(pump * 3 / 13))}", line)
        elif line.startswith("Mrel") and release > 1:
            line = re.sub(r"\bm=\d+\b", f"m={release}", line)
        out.append(line)
    return out


def decode(values):
    words = []
    for pe in range(3):
        bits = [
            int(
                values(f"x0b{pe * 6 + b:02d}c0z1h")
                > values(f"x0b{pe * 6 + b:02d}c0z0h")
            )
            for b in range(6)
        ]
        words.append(
            (bits[0] * 2 + bits[1], bits[2] * 8 + bits[3] * 4 + bits[4] * 2 + bits[5])
        )
    return tuple(words)


def rail_errors(values, vdd):
    out = []
    for bit in range(18):
        low, high = values(f"x0b{bit:02d}c0z0h"), values(f"x0b{bit:02d}c0z1h")
        one = high > low
        out += [abs(low - (0.0 if one else vdd)), abs(high - (vdd if one else 0.0))]
    return out
