from math import pi


def endurance_trace(
    stimulus="all_zero",
    port_current=0.0,
    cycles=116,
    drain=0.002,
    droop=0.003,
    phase=3,
    stop=None,
    spoil=None,
    required=True,
    **changes,
):
    import numpy as np

    from virtual_lab.engine import Netlist, Trace
    from virtual_lab.silicon import run_dot
    from virtual_lab.twin import Case

    case = Case(
        "check",
        cycles=cycles,
        stimulus=stimulus,
        sentinel=False,
        endurance_required=required,
        **changes,
    )
    net = Netlist()
    net.source("bat", "bat", "0", "1", "battery")
    net.r("load", "bat", "0", 1, "coil_copper")
    net.port("die", "bat", "core", "core")
    net.inductor("tank", "p", "0", 1, "coil_field")
    t = np.linspace(0, case.enable_s + cycles * 1e-6, (cycles + 6) * 100 + 1)
    u = (t - case.enable_s) * 1e6
    zero = np.zeros_like(t)
    high = zero + case.vdd
    load = np.where(u < 0.25, case.vdd, 0)
    data = {
        "time": t,
        "bat": zero + 1,
        "i(vbat)": zero + drain - 1 - port_current,
        "i(vdie)": zero + port_current,
        "i(ltank)": np.sqrt(2 * (1e-4 - drain * t)),
        "init": load,
        "ld": load,
        "vdd": high,
        "vioa": high,
        "pgnd": zero,
        "star": high / 2,
        "i(vos)": zero,
        "i(vio)": zero,
        "b_vcore": high,
        "b_vpil": high,
        "i(lw1)": zero,
        "i(lw29)": zero,
    }
    for k in range(4):
        angle = 2 * pi * (u - 0.5 - k / 4 - (phase / 360 if k == 1 else 0))
        wave = np.sin(angle)
        if k == 2:
            wave = np.where((u > 19) & (wave > 0), (1 - droop) * wave, wave)
        if stop is not None:
            wave = np.where(u > stop, -1, wave)
        data[f"d_ck{k}"] = data[f"d_tk{k}"] = (1 + wave) * case.vdd / 2
        data[f"i(vesd_ck{k})"] = data[f"i(vesd_tk{k})"] = zero
        for b in range(5):
            data[f"bt{k}{b}"] = zero
    samples = np.maximum(0, u.astype(int))
    words = np.zeros((cycles + 1, 3), dtype=int)
    if stimulus == "active":
        for i in range(cycles + 1):
            words[i] = [x << 4 | a for x, a in run_dot(i)]
    for bit in range(18):
        digits = (words[:, bit // 6] >> (5 - bit % 6)) & 1
        one = digits[samples] * case.vdd
        data[f"x0b{bit:02d}c0z0h"] = high - one
        data[f"x0b{bit:02d}c0z1h"] = one
    if spoil:
        spoil(data, u)
    return net, Trace(data), case
