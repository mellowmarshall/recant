from circuit import execute, reference
from stages import groups
import numpy as np
from r4lal import (
    MAX_RESIDUAL_PCT,
    SENSE_OHM,
    VDD,
    WIRE_FF,
    RAMP_NS,
    clocks,
    rail,
    layout,
)


def plots(path):
    with path.open("rb") as stream:
        while first := stream.readline():
            if not first.startswith(b"Title:"):
                raise ValueError(path)
            header = {}
            for line in stream:
                if line.strip() == b"Variables:":
                    break
                key, value = line.decode().split(":", 1)
                header[key] = value.strip()
            n = int(header["No. Points"])
            width = int(header["No. Variables"])
            names = [stream.readline().decode().split()[1] for _ in range(width)]
            if stream.readline() != b"Binary:\n" or len(set(names)) != width:
                raise ValueError(path)
            a = np.frombuffer(stream.read(8 * n * width), dtype="=f8").reshape(n, width)
            if n < 2 or not np.isfinite(a).all() or not (np.diff(a[:, 0]) > 0).all():
                raise ValueError(path)
            yield dict(zip(names, a.T, strict=True))


def timing(t, depth):
    last = len(clocks(depth)) - 1
    ticks = t * 1e9 / RAMP_NS
    if ticks[0] != 0 or abs(ticks[-1] - last) > 1e-7:
        raise ValueError("incomplete transient")
    step = ticks[:-1]
    restart = (abs(step - step.round()) < 1e-9) | (abs(step - last + 3.5) < 1e-9)
    return ticks, restart


def ledger(
    data, meters, nodes, ports, depth, source_scale=1, channel_scale=1, weak_scale=1
):
    t = data["time"]
    ticks, restart = timing(t, depth)
    dt = np.diff(t) * 1e15

    def v(n):
        return data[f"v({n})"]

    def current(p):
        return data[f"i(v{p})"] * source_scale

    def charge(x):
        return dt * np.where(restart, x[1:], (x[:-1] + x[1:]) / 2)

    def work(u, i):
        return (u[1:] + u[:-1]) @ charge(i) / 2

    supply = -sum(work(v("u" + p), current(p)) for p in ports)
    supply -= sum(
        work(v(p), current(p)) for p in ("well", "ld0", "ld1", "rst0", "rst1")
    )
    feeder = sum(work(v(p) - v("u" + p), current(p)) for p in ports)
    mos = trap = 0.0
    for terminal, node in meters.items():
        drop = v(node) - v(terminal)
        amps = drop / SENSE_OHM
        feeder += work(drop, amps)
        term = work(v(terminal), amps)
        if terminal[0] in "dskh":
            term *= channel_scale
        if terminal[0] in "kahw":
            term *= weak_scale
            trap += term
        mos += term
    storage = sum(WIRE_FF * (v(n)[-1] ** 2 - v(n)[0] ** 2) / 2 for n in nodes)
    if supply <= 0 or mos <= 0:
        raise ValueError("energy ledger failed with nonpositive work")
    residual = 100 * abs(supply - feeder - mos - storage) / supply
    if not (0 <= residual <= MAX_RESIDUAL_PCT):
        raise ValueError(f"energy ledger failed {residual}%")
    phases = []
    for k in range(4):
        h, low = f"p{k}0", f"p{k}1"
        dv = np.diff(v("u" + h))
        active = dv > 1e-8
        phases.append(charge(current(low) - current(h))[active].sum() / (2 * VDD))
    return dict(
        energy_fj=supply,
        feeder_fj=feeder,
        mos_fj=mos,
        trap_fj=trap,
        storage_fj=storage,
        residual_pct=residual,
        rise_ff=phases,
        points=len(ticks),
    )


def decode(data, circuit, words):
    depth = layout(circuit)[2]
    ticks, _ = timing(data["time"], depth)

    def state(words):
        return [(word >> bit) & 1 for word in words for bit in range(circuit.n)] + [
            0
        ] * (circuit.wires - circuit.inputs)

    launch = state(words)
    states = [launch]
    for bank in groups(circuit):
        states.append(execute(states[-1], bank, 1))
    if states[-1] != state(reference(circuit.kind, circuit.n, words)):
        raise ValueError("gate reference mismatch")
    errors = []
    for i, bits in enumerate(states):
        stage = 2 * i
        for at in (stage + 3.95, 2 * depth + 4.95 - stage):
            for b, bit in enumerate(bits):
                for z in range(2):
                    for side in range(2):
                        name = rail((stage, b, 0), z, side)
                        voltage = np.interp(at, ticks, data[f"v({name})"])
                        error = abs(voltage - VDD * ((bit == z) ^ side))
                        if error > 0.2 * VDD:
                            raise ValueError((name, at, voltage, bit, words))
                        errors.append(error)
    return dict(max_error_v=max(errors), bits_per_direction=len(states) * len(launch))


def measure(folder, circuit, words, pdk, corrupt=False):
    from r4lal import deck

    net, meters, nodes, ports = deck(pdk, circuit, words)
    if net != (folder / "dut.cir").read_text():
        raise ValueError("netlist mismatch")
    (data,) = plots(folder / "wave.raw")
    args = (data, meters, nodes, ports, layout(circuit)[2])
    result = ledger(*args)
    if corrupt:
        for fault in (
            dict(source_scale=1.1),
            dict(channel_scale=1.1),
            dict(weak_scale=0),
        ):
            try:
                ledger(*args, **fault)
            except ValueError as err:
                if "energy ledger failed" not in str(err):
                    raise
            else:
                raise ValueError("corrupt trace accepted")
    return result | decode(data, circuit, words)
