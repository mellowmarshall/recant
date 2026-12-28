import math

import numpy as np


def channel_vector(cell, i):
    if cell.process == "gf180":
        return f"@m0_{i}[id]"
    return f"@n0_{i}[ids]"


def channel_energy(cell, copies, grouped, plot, value, energy):
    nodes = {"0": 0.0, "vdd": cell.vdd, "ld": value("v(ld)"), "ldb": value("v(ldb)")}
    nodes.update((f"s{k}", value(f"v(s{k})")) for k in range(4))
    nodes.update((name, value(f"v({name}_0)")) for name in cell.signals)
    power = np.zeros((len(nodes["ld"]), 3))
    scale = 1 if grouped else copies
    for i, (d, g, s, model) in enumerate(cell.fets):
        key = channel_vector(cell, i)
        current = value(key if key in plot else f"i({key})")
        vd, vg, vs = nodes[d], nodes[g], nodes[s]
        bias = (
            np.maximum(vd, vs) - vg
            if model.startswith("p")
            else vg - np.minimum(vd, vs)
        )
        drop = np.abs(vd - vs)
        loss = scale * np.abs(current) * drop
        off = bias < 0.1 * cell.vdd
        large = drop > 0.1 * cell.vdd
        power[:, 0] += np.where(off | large, 0, loss)
        power[:, 1] += np.where(off, loss, 0)
        power[:, 2] += np.where(large & ~off, loss, 0)
    return dict(zip(("adiabatic", "leakage", "nonadiabatic"), map(energy, power.T)))


def oscillator(tank, vdd):
    c, inductance, z, loss, gain, lock, amp = tank.values()
    lines = [f"Vbat bat 0 {vdd}", f"Vmid mid 0 {vdd / 2}"]
    for k in range(4):
        p, prev = f"p{k}", (k - 1) % 4
        x = f"v({p},mid)"
        y = f"({z}*i(L{k}))"
        drive = (
            f"(({loss}+{gain}*(1-({x}*{x}+{y}*{y})/{amp**2}))*{x}"
            f"+{lock}*({z}*i(L{prev})-{x}))/{z}"
        )
        a = -k * math.pi / 2
        lines.extend(
            [
                f"Cpad{k} {p} 0 {c} ic={vdd / 2 + amp * math.sin(a)}",
                f"L{k} {p} z{k} {inductance} ic={-amp * math.cos(a) / z}",
                f"Rcoil{k} z{k} mid {loss * z}",
                f"Bpilot{k} cmd{k} 0 V={drive}",
                f"Bhigh{k} bat {p} I=max(0,v(cmd{k}))",
                f"Blow{k} {p} 0 I=max(0,-v(cmd{k}))",
            ]
        )
    return lines


def deck(cell, copies, tank, grouped=False):
    vdd = cell.vdd
    period = 1 / cell.hz
    lines = [
        f"Vcore vdd 0 {vdd}",
        f"Vld ld 0 PWL(0 {vdd} {0.055 * period} {vdd} {0.065 * period} 0)",
        f"Vldb ldb 0 PWL(0 0 {0.055 * period} 0 {0.065 * period} {vdd})",
    ]
    saved = ["i(vcore)", "i(vldb)", "v(ld)", "v(ldb)", "i(vld)"]
    if tank:
        lines.extend(oscillator(tank, vdd))
        saved.extend(["i(vbat)", "i(vmid)"])
    for k, r in enumerate(cell.resistance):
        if tank:
            saved.extend([f"i(l{k})", f"v(cmd{k})"])
        else:
            lines.append(
                f"Vp{k} p{k} 0 sin({vdd / 2} {vdd / 2} {cell.hz} 0 0 {-90 * k})"
            )
            saved.append(f"i(vp{k})")
        lines.extend([f"Rtree{k} p{k} tap{k} {r}", f"Vtap{k} tap{k} s{k} 0"])
        saved.extend([f"v(p{k})", f"v(s{k})", f"i(vtap{k})"])
    prefix = "M" if cell.process == "gf180" else "N"
    initial = dict(zip(cell.nodes, cell.initial()))
    mult = copies if grouped else 1
    suffix = f" m={mult}" if mult > 1 else ""
    for j in range(copies // mult):

        def net(node):
            return f"{node}_{j}" if node.startswith("x") else node

        if cell.memory:
            lines.append(
                ".ic " + " ".join(f"v({net(k)})={initial[k]}" for k in cell.memory)
            )
        for i, (d, g, s, model) in enumerate(cell.fets):
            bulk = "0" if model.startswith("n") else "vdd"
            lines.append(
                f"{prefix}{j}_{i} {net(d)} {net(g)} {net(s)} {bulk} {model}{suffix}"
            )
        for i, (a, b, value) in enumerate(cell.caps):
            lines.append(f"C{j}_{i} {net(a)} {net(b)} {value * mult}")
    saved.extend(f"v({s}_0)" for s in cell.signals)
    saved.extend(channel_vector(cell, i) for i in range(len(cell.fets)))
    return "\n".join(lines), saved


def crossing(t, p, middle):
    i = np.flatnonzero((p[:-1] < middle) & (p[1:] >= middle))
    return t[i] + (middle - p[i]) * (t[i + 1] - t[i]) / (p[i + 1] - p[i])


def reference(spice, cell, copies, tank, steps, cycles, grouped=False):
    body, saved = deck(cell, copies, tank, grouped)
    dt = 1 / (steps * cell.hz)
    stop = cycles / cell.hz
    analysis = f"tran {dt} {stop} 0 {dt}" + (" uic" if tank else "")
    commands = [
        "save " + " ".join(saved[i : i + 512]) for i in range(0, len(saved), 512)
    ]
    commands.extend([analysis, "write out.raw all"])
    (plot,) = spice.run(body, "\n".join(commands))
    missing = [key for key in saved if key not in plot and f"i({key})" not in plot]
    if missing:
        raise ValueError(
            f"ngspice omitted {len(missing)} requested vectors including {missing[0]}"
        )
    t = plot["time"]
    if abs(t[-1] - stop) > dt * 0.001 or np.any(np.diff(t) <= 0):
        raise ValueError("ngspice transient did not finish")
    if tank:
        pos = crossing(t, plot["v(p0)"], cell.vdd / 2)
        if len(pos) < 2 * cell.orbit + 1:
            raise ValueError("too few autonomous cycles")
        pos = pos[pos > 0.5 / cell.hz]
        cycles = (len(pos) // cell.orbit) * cell.orbit
        if cycles < 2 * cell.orbit:
            raise ValueError("too few complete autonomous orbits")
        start, end = pos[cycles - cell.orbit - 1], pos[cycles - 1]
    else:
        start, end = stop - cell.orbit / cell.hz, stop
    times = np.r_[start, t[(t > start) & (t < end)], end]

    def value(key):
        return np.interp(times, t, plot[key])

    def four(fmt):
        return np.stack([value(fmt.format(k)) for k in range(4)], axis=1)

    def energy(power):
        return np.trapezoid(power, times, axis=0).sum() / cell.orbit

    p = four("v(p{})")
    s = four("v(s{})")
    tree = four("i(vtap{})")
    dc = (
        -cell.vdd * value("i(vcore)")
        - value("v(ldb)") * value("i(vldb)")
        - value("v(ld)") * value("i(vld)")
    )
    ledger = dict(
        core=energy(dc) + energy(s * tree),
        h_tree=energy(tree**2 * cell.resistance),
        pilot=0.0,
        rf_coil=0.0,
        storage=0.0,
    )
    channels = channel_energy(cell, copies, grouped, plot, value, energy)
    ledger.update(channels, channel=sum(channels.values()))
    if tank:
        il = four("i(l{})")
        cmd = four("v(cmd{})")
        stored = 0.5 * (tank.capacitance * p**2 + tank.inductance * il**2)
        ledger.update(
            battery=energy(dc - cell.vdd * (value("i(vbat)") + 0.5 * value("i(vmid)"))),
            pilot=energy(np.maximum(cmd, 0) * cell.vdd - p * cmd),
            rf_coil=energy(tank.impedance * tank.loss * il**2),
            storage=(stored[-1] - stored[0]).sum() / cell.orbit,
        )
    else:
        ledger["battery"] = energy(dc) - energy(p * four("i(vp{})"))
    rails = np.stack([value(f"v({name}_0)") for name in cell.signals], axis=1)
    return times - start, np.column_stack((p, s, rails)), ledger
