from math import log, pi, sqrt

import numpy as np

MU0 = 4e-7 * pi

SIDES = {
    "W": {1: "vcore", 2: "vss", 3: "obs", 4: "dat", 7: "vio"},
    "S": {11: "vss", 20: "vio"},
    "E": {28: "vss", 29: "vpil", 30: "star"},
    "N": {
        31: "tk3",
        32: "ck3",
        33: "tk2",
        34: "ck2",
        35: "vss",
        36: "tk1",
        37: "ck1",
        38: "tk0",
        39: "ck0",
        40: "vss",
    },
}
CLOCK_PADS = [f"{kind}{k}" for k in range(4) for kind in ("tk", "ck")]


def self_inductance(length, radius):
    return MU0 * length / (2 * pi) * (log(2 * length / radius) - 0.75)


def mutual_inductance(length, spacing):
    u = length / spacing
    return (
        MU0
        * length
        / (2 * pi)
        * (log(u + sqrt(1 + u * u)) - sqrt(1 + 1 / (u * u)) + 1 / u)
    )


def wire_matrix(pins, length, radius, pitch):
    size = len(pins)
    matrix = np.empty((size, size))
    for i in range(size):
        for j in range(size):
            gap = abs(pins[i] - pins[j]) * pitch
            matrix[i, j] = (
                self_inductance(length, radius)
                if i == j
                else mutual_inductance(length, gap)
            )
    if np.linalg.eigvalsh(matrix).min() <= 0:
        raise ValueError("bondwire inductance matrix is not positive definite")
    return matrix


def mos(name, d, g, s, width, pmos=False, bulk="0", m=1, family="3p3", length=None):
    length = length or (0.28 if family == "3p3" else 0.7)
    area, edge = 0.48 * width, 2 * width + 0.96
    size = f"w={width:g}u l={length:g}u as={area:g}p ad={area:g}p ps={edge:g}u pd={edge:g}u m={m}"
    model = ("pmos_" if pmos else "nmos_") + family
    return f"{'X' if family == '6p0' else 'M'}{name} {d} {g} {s} {bulk} {model} {size}"


def emit_wires(net, case):
    radius = 12.5e-6
    for side, pins in SIDES.items():
        order = sorted(pins)
        matrix = wire_matrix(
            order, case.wire_mm * 1e-3, radius, case.wire_pitch_mm * 1e-3
        )
        for i, pin in enumerate(order):
            name = pins[pin]
            board = "pgnd" if name == "vss" else f"b_{name}"
            die = "0" if name == "vss" else f"d_{name}"
            net.inductor(f"w{pin}", board, f"w{pin}", matrix[i, i], "bond_field")
            net.r(f"w{pin}", f"w{pin}", die, case.wire_ohm, "bond_copper")
            net.r(f"wd{pin}", board, f"w{pin}", 100.0, "bond_copper")
            if name != "vss":
                net.c(f"lf{pin}", board, "pgnd", 0.2e-12, "lead_field")
            for j in range(i):
                ratio = matrix[i, j] / sqrt(matrix[i, i] * matrix[j, j])
                net.k(
                    f"w{order[j]}_{pin}", f"w{order[j]}", f"w{pin}", ratio, "bond_field"
                )
        for left, right in zip(order, order[1:]):
            if right == left + 1:
                nodes = [
                    "pgnd" if pins[p] == "vss" else f"b_{pins[p]}"
                    for p in (left, right)
                ]
                net.c(f"ll{left}", *nodes, 0.05e-12, "lead_field")
    if case.epad:
        net.inductor("ep", "pgnd", "epm", 0.15e-9, "bond_field")
        net.r("ep", "epm", "0", 0.02, "bond_copper")
        net.r("epd", "pgnd", "epm", 20.0, "bond_copper")


def emit_esd(net, name, case):
    pad, inner = f"d_{name}", f"e_{name}"
    area = case.esd_um2
    edge = area / 50 * 2 + 100 * area / 150
    size = f"area={area}p pj={edge:.4g}u"
    net.c(f"pm_{name}", pad, "0", 0.3e-12, "pad_metal")
    net.port(f"esd_{name}", pad, inner, "esd")
    net.raw(f"Resd_{name} {inner} {inner}r {case.esd_ohm}")
    net.raw(
        f"Desdn_{name} 0 {inner}r np_6p0 {size}",
        f"Desdp_{name} {inner}r vioa pn_6p0 {size}",
    )
    if name in CLOCK_PADS and case.sentinel:
        well, sub = f"nw_{name}", f"ps_{name}"
        net.raw(
            f"Rnw_{name} vioa {well} {case.well_ohm}",
            f"Rps_{name} {sub} 0 {case.well_ohm}",
            f"Cnw_{name} {well} 0 0.5p",
            f"Cps_{name} {sub} 0 0.2p",
            f"Xinj_{name} {well} {sub} {inner}r 0 vnpn_10x10",
            f"Xinp_{name} {sub} {well} {inner}r vpnp_10x10",
            f"Xpnp_{name} {sub} {well} vioa vpnp_10x10",
            f"Xnpn_{name} {well} {sub} 0 0 vnpn_10x10",
        )
        net.save(well, sub)
    net.save(inner, f"{inner}r")


def emit_rail_clamp(net, tag, rail_node):
    rail = f"cl_{tag}"
    net.port(f"cl_{tag}", rail_node, rail, "rail_clamp")
    net.raw(
        f"Rcl_{tag} {rail} {rail}rc 100k",
        f"Ccl_{tag} {rail}rc 0 10p",
        mos(f"clp_{tag}", f"{rail}g", f"{rail}rc", rail, 40, True, rail, family="6p0"),
        mos(f"cln_{tag}", f"{rail}g", f"{rail}rc", "0", 10, family="6p0"),
        mos(f"clb_{tag}", rail, f"{rail}g", "0", 50, m=40, family="6p0"),
        f"Desdn_{tag} 0 {rail} np_6p0 area=3000p pj=2120u",
    )
    net.save(f"{rail}g")


def emit_package(net, case):
    emit_wires(net, case)
    net.port("ioa", "d_vio", "vioa", "io_domain")
    net.save("vioa")
    for name in CLOCK_PADS + ["obs", "dat", "star"]:
        emit_esd(net, name, case)
    emit_rail_clamp(net, "core", "d_vcore")
    emit_rail_clamp(net, "pil", "d_vpil")
    emit_rail_clamp(net, "io", "d_vio")
    for name, cap in (
        ("vcore", case.decap_core_pf),
        ("vpil", case.decap_pilot_pf),
        ("vio", 50.0),
    ):
        net.r(f"dc_{name}", f"d_{name}", f"dcx_{name}", 1.0, "die_decap")
        net.c(f"dc_{name}", f"dcx_{name}", "0", cap * 1e-12, "die_decap")
