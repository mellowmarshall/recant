from math import ceil

from .isolation import PILOT_INTERFACE
from .package import mos
from .silicon import load_pilot, scaled_pilot

TRIM_WIRE_OHM = (21.2461, 13.8016, 14.1222, 20.2968, 25.8484)
MIM_UNIT_F = "(1.99e-3*306.25e-12+2.383e-10*70e-6)*mim_corner_2p0fF"
TRIM_PLATE_FF = (8.1648, 14.5078, 30.9196, 64.0673, 132.4888)


def wide(name, d, g, s, width, pmos=False, bulk="0", m=1):
    fingers = ceil(width / 20)
    return mos(name, d, g, s, width / fingers, pmos, bulk, m * fingers)


def inverter(name, a, b, width, rail):
    return [
        wide(f"n{name}", b, a, "0", width),
        wide(f"p{name}", b, a, rail, 2 * width, True, rail),
    ]


def emit_pilot(net, case, artifacts):
    net.port("os", "d_vpil", "osc", "pilot")
    net.port("bu", "d_vpil", "launch", "pilot")
    net.port("boot", "d_star", "sboot", "pilot")
    for k in range(4):
        net.port(f"act{k}", f"d_tk{k}", f"d{k}", "pilot")
    net.private(
        "pilot",
        scaled_pilot(load_pilot(artifacts), case.pump, case.release),
        PILOT_INTERFACE,
    )
    if case.launch == "oneshot":
        net.source(
            "en",
            "b_en",
            "pgnd",
            f"PWL(0 0 {case.enable_s:.9g} 0 {case.enable_s + 5e-9:.9g} {case.vdd})",
            "enable",
        )
        net.r("en", "b_en", "en", 100, "enable")
        net.raw(
            *inverter("en1", "en", "enb", 2, "launch"),
            "Rend enb enbd 40k",
            "Cend enbd 0 1p",
            wide("nnd1", "pub", "en", "pum", 4),
            wide("nnd2", "pum", "enbd", "0", 4),
            wide("pnd1", "pub", "en", "launch", 4, True, "launch"),
            wide("pnd2", "pub", "enbd", "launch", 4, True, "launch"),
            *inverter("en2", "pub", "pul", 6, "launch"),
            wide("dld", "rcld", "pul", "0", 10),
            wide("dinit", "rcinit", "pul", "0", 10),
        )
        if case.park:
            net.raw(*inverter("park", "enb", "enx", 4, "launch"))
            for k in range(4):
                net.raw(
                    wide(f"pkn{k}", f"d{k}", "enb", "sboot", 40),
                    wide(f"pkp{k}", f"d{k}", "enx", "sboot", 80, True, "launch"),
                )
    net.save("init", "ld", "ldb", "initb")


def emit_trim(net, case):
    for k in range(4):
        for bit in range(5):
            plate, units = f"bt{k}{bit}", 2**bit
            net.raw(
                f"Cmim{k}{bit} d{k} {plate}w '{units}*{MIM_UNIT_F}'",
                f"Rbt{k}{bit} {plate}w {plate} {TRIM_WIRE_OHM[bit]}",
                f"Cbt{k}{bit} {plate} 0 {TRIM_PLATE_FF[bit]}f",
                mos(
                    f"bt{k}{bit}",
                    plate,
                    "osc" if case.trim_code[k] >> bit & 1 else "0",
                    "0",
                    10,
                    m=units,
                ),
            )
            net.save(plate)


def emit_request_gate(net):
    net.raw(
        wide("rgn", "p0low", "d_ck0", "0", 4),
        wide("rgp", "p0low", "d_ck0", "drv", 0.5, True, "drv"),
        *inverter("rgb", "p0low", "p0lowb", 2, "drv"),
        wide("rgin", "reqs", "p0low", "ctl", 2),
        wide("rgip", "reqs", "p0lowb", "ctl", 4, True, "drv"),
        *inverter("rgs", "reqs", "reqsb", 2, "drv"),
        *inverter("rgq", "reqsb", "ctlq", 2, "drv"),
        wide("rgfn", "reqs", "p0lowb", "ctlq", 1),
        wide("rgfp", "reqs", "p0low", "ctlq", 2, True, "drv"),
    )
    net.save("p0low", "reqs", "ctlq")


def emit_direction(net, case):
    drives, width = [], 360
    net.source(
        "req",
        "ctl",
        "pgnd",
        f"PWL(0 0 {case.reverse_s:.9g} 0 {case.reverse_s + 3e-9:.9g} {case.vdd})",
        "enable",
    )
    net.port("drv", "d_vpil", "drv", "direction")

    def tr(d, g, s, w, pmos=False):
        drives.append(
            wide(f"zc{len(drives)}", d, g, s, w, pmos, "drv" if pmos else "0")
        )

    one, three, request = "d_ck1", "d_ck3", "ctl"
    if case.dir_req_gate_p0_low:
        emit_request_gate(net)
        request = "ctlq"
    for gate, up, down in (
        (request, "nena", "zm1"),
        ("d_ck0", "zm1", "zm2"),
        ("dirb", "zm2", "0"),
    ):
        tr("nena", gate, "drv", 1.2, True)
        tr(up, gate, down, 2)
    tr("ena", "nena", "0", 2)
    tr("ena", "nena", "drv", 4, True)
    tr("tail", "ena", "foot", 18)
    tr("foot", one, "0", 8)
    tr("refd", three, "tail", 4)
    tr("cmpb", one, "tail", 4.3)
    tr("refd", "refd", "drv", 4, True)
    tr("cmpb", "refd", "drv", 4, True)
    tr("cmpb", "ena", "drv", 1.5, True)
    tr("nctl", request, "0", 1)
    tr("nctl", request, "drv", 2, True)
    tr("req", "nctl", "0", 3)
    tr("req", "cmpb", "drv", 4, True)
    tr("req", "n0", "0", 0.4)
    tr("req", "n0", "drv", 0.8, True)
    net.raw(*drives, "Creq req 0 10f")
    for i, (a, b, w) in enumerate(
        (("req", "n0", 3), ("n0", "n1", 12), ("n1", "dirb", 60), ("dirb", "dir", 90))
    ):
        net.raw(*inverter(f"dir{i}", a, b, w, "drv"))
    net.raw(
        "Rdir dir gate 3",
        "Rdirb dirb gateb 3",
        "Cgate gate 0 80f",
        "Cgateb gateb 0 80f",
    )
    for out in (1, 3):
        for src in (1, 3):
            on, off = ("gateb", "gate") if out == src else ("gate", "gateb")
            net.raw(
                wide(f"sn{out}{src}", f"rt{out}", on, f"d_ckx{src}", width),
                wide(
                    f"sp{out}{src}",
                    f"rt{out}",
                    off,
                    f"d_ckx{src}",
                    2 * width,
                    True,
                    "drv",
                ),
            )
    net.save("gate", "gateb", "ctl", "ena", "cmpb", "refd", "req", "tail", "nena")


def emit_core_ports(net, case):
    net.port("am", "d_vcore", "vdd", "core")
    for k in range(4):
        inner = f"d_ckx{k}" if case.crossbar and k % 2 else f"rt{k}"
        net.port(f"clk{k}", f"d_ck{k}", inner, "core")
        if case.core_match_pf[k]:
            net.raw(f"Cxm{k} rt{k} 0 {case.core_match_pf[k]:.4g}p")


def emit_observer(net):
    net.raw(
        wide("obsf", "0", "lf0", "e_obs", 100, True, "e_obs"),
        wide("obsb", "e_obs", "obsg", "vioa", 40, True, "vioa"),
        mos("obsr", "obsg", "obsg", "vioa", 4, True, "vioa"),
        "Robs obsg 0 45k",
    )


def emit_aggressor(net, case):
    start, period = case.aggressor_s, 1.37e-6
    pulse = f"PULSE(0 {case.vio} {start:.9g} 0.5n 0.5n {period / 2:.9g} {period:.9g})"
    net.source("agg", "agg", "0", pulse, "aggressor_gate")
    net.port("aggi", "agg", "aggi", "aggressor_gate")
    net.raw(
        mos("aggn", "e_dat", "aggi", "0", 25, m=8, family="6p0"),
        mos("aggp", "e_dat", "aggi", "vioa", 25, True, "vioa", 20, family="6p0"),
    )


def emit_control(net, case, artifacts):
    emit_pilot(net, case, artifacts)
    emit_trim(net, case)
    emit_core_ports(net, case)
    if case.crossbar:
        emit_direction(net, case)
    if case.observer:
        emit_observer(net)
    if case.aggressor:
        emit_aggressor(net, case)
