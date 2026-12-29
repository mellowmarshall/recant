from math import pi

from . import coils

PROBES = {
    "passive": {
        "tip_ohm": 50.0,
        "farad": 10e-12,
        "leak_ohm": 10e6,
        "lead_h": 120e-9,
        "lead_ohm": 0.2,
    },
    "active": {
        "tip_ohm": 20.0,
        "farad": 1e-12,
        "leak_ohm": 1e6,
        "lead_h": 5e-9,
        "lead_ohm": 0.05,
    },
    "dummy": {
        "tip_ohm": 0.1,
        "farad": 10e-12,
        "leak_ohm": 1e12,
        "lead_h": 0.5e-9,
        "lead_ohm": 0.02,
    },
}


def emit_decap(net, tag, node, farad, esr, esl):
    net.inductor(f"dk_{tag}", node, f"dk_{tag}a", esl, "board_decap")
    net.r(f"dk_{tag}", f"dk_{tag}a", f"dk_{tag}b", esr, "board_decap")
    net.r(f"dkd_{tag}", node, f"dk_{tag}a", 10.0, "board_decap")
    net.c(f"dk_{tag}", f"dk_{tag}b", "pgnd", farad, "board_decap")


def ramped(volt, seconds):
    return f"PWL(0 0 {seconds:.6g} {volt:.6g})" if seconds else f"{volt:.6g}"


def emit_supplies(net, case):
    net.source("bat", "vbatp", "pgnd", ramped(case.vdd, case.ramp_s), "battery")
    if case.board_pdn:
        net.r("cab", "vbatp", "vcab", case.supply_ohm, "pdn")
        net.inductor("cab", "vcab", "vbrd", case.supply_h, "pdn_field")
        emit_decap(net, "blk", "vbrd", case.bulk_f, case.bulk_esr_ohm, 1e-9)
        for rail in ("vcore", "vpil"):
            net.r(f"sns_{rail}", "vbrd", f"b_{rail}", 0.1, "pdn")
            emit_decap(net, rail, f"b_{rail}", case.bulk_f / 5, 0.1, 0.5e-9)
    else:
        net.r("cab", "vbatp", "vbrd", 0.01, "pdn")
        for rail in ("vcore", "vpil"):
            net.r(f"sns_{rail}", "vbrd", f"b_{rail}", 0.01, "pdn")
    net.source("io", "viop", "pgnd", ramped(case.vio, case.ramp_s), "io_supply")
    net.r("io", "viop", "b_vio", case.vio_ohm, "pdn")
    if case.board_pdn:
        emit_decap(net, "vio", "b_vio", case.bulk_f, 0.1, 0.8e-9)


def emit_star(net, case):
    share = 0.5 if case.star_settled_v is None else case.star_settled_v / case.vdd
    net.c("sta", "vbrd", "star", 9.4e-9 * share, "star_field")
    net.c("stb", "star", "pgnd", 9.4e-9 * (1 - share), "star_field")
    net.r("sta", "vbrd", "star", case.star_ohm, "star_divider")
    net.r("stb", "star", "pgnd", case.star_ohm, "star_divider")
    net.r("starx", "star", "b_star", 0.05, "star_divider")
    if case.star_drive_ohm:
        net.source(
            "star",
            "stard",
            "pgnd",
            ramped(case.vdd / 2 + case.star_offset_v, case.ramp_s),
            "star_supply",
        )
        if case.star_release_s:
            when = case.enable_s + case.star_release_s
            net.raw(f"Vhold hold 0 PWL(0 1 {when:.9g} 1 {when + 50e-9:.9g} 0)")
            net.raw(
                f".model holdsw sw(ron={case.star_drive_ohm} roff=1e9 vt=0.5 vh=0.01)",
                "Shold starm star hold 0 holdsw",
            )
            net.meter("stard", "stard", "starm", "star", "star_divider")
        else:
            net.r("stard", "stard", "star", case.star_drive_ohm, "star_divider")


def emit_traces(net, case):
    mm = case.trace_mm
    for k in range(4):
        tank, core = f"tk{k}", f"cj{k}"
        for kind, node in (("tk", tank), ("ck", core)):
            net.inductor(
                f"pt_{kind}{k}", node, f"pt_{kind}{k}", 0.7e-9 * mm, "trace_field"
            )
            net.r(
                f"pt_{kind}{k}",
                f"pt_{kind}{k}",
                f"b_{kind}{k}",
                1e-3 * mm,
                "trace_copper",
            )
            net.r(f"ptd_{kind}{k}", node, f"pt_{kind}{k}", 20.0 * mm, "trace_copper")
            net.c(f"pt_{kind}{k}", node, "pgnd", 0.12e-12 * mm, "trace_field")
        net.c(f"ptx{k}", tank, core, 0.01e-12 * mm + 0.3e-12, "trace_field")
        if case.jumper:
            net.inductor(f"jp{k}", tank, f"jp{k}", 3e-9, "trace_field")
            net.r(f"jp{k}", f"jp{k}", core, 0.02, "trace_copper")
            net.r(f"jpd{k}", tank, f"jp{k}", 100.0, "trace_copper")
        net.r(f"c0g{k}", tank, f"cog{k}", 0.05, "board_trim")
        net.c(
            f"c0g{k}",
            f"cog{k}",
            "pgnd",
            max(case.board_trim_pf[k], 1e-3) * 1e-12,
            "board_trim",
        )
    for left, right in ((3, 2), (1, 0)):
        net.c(
            f"ptn{left}{right}", f"cj{left}", f"tk{right}", 0.01e-12 * mm, "trace_field"
        )


def make_coil(case):
    if case.coil_json:
        coil = coils.from_em3d(case.coil_json, case.temp_c, case.coil_id)
    else:
        coil = coils.wind(case.coil, case.temp_c, case.coil_h)
    return coils.degrade(coil, case.coil_loss) if case.coil_loss != 1 else coil


def emit_tank(net, case):
    if case.tank == "none":
        return None
    coil = make_coil(case)
    if case.tank == "four":
        for k in range(4):
            coils.emit_single(net, k, f"tk{k}", "star", coil)
    elif case.tank == "pair":
        for pair in ((0, 2), (1, 3)):
            coils.emit_coupled(
                net,
                pair,
                f"tk{pair[0]}",
                f"tk{pair[1]}",
                "star",
                coil,
                case.coupling,
                case.interwinding_pf * 1e-12,
            )
    else:
        raise ValueError(f"unknown tank {case.tank}")
    return coil


def emit_probe(net, tag, node, kind):
    spec = PROBES[kind]
    net.r(f"probe{tag}t", node, f"probe{tag}", spec["tip_ohm"], "probe")
    net.c(f"probe{tag}", f"probe{tag}", f"probe{tag}g", spec["farad"], "probe_field")
    net.r(f"probe{tag}l", f"probe{tag}", f"probe{tag}g", spec["leak_ohm"], "probe")
    net.inductor(
        f"probe{tag}", f"probe{tag}g", f"probe{tag}h", spec["lead_h"], "probe_field"
    )
    net.r(f"probe{tag}h", f"probe{tag}h", "pgnd", spec["lead_ohm"], "probe")
    net.r(f"probe{tag}d", f"probe{tag}g", f"probe{tag}h", 300.0, "probe")


def emit_external_drive(net, case):
    for k in range(4):
        half = case.vdd / 2
        envelope = f"min(time/{case.ramp_s:.6g},1)"
        wave = f"{half:.6g}+{half * case.drive_gain:.6g}*sin({2 * pi * case.freq_hz:.12g}*time-{k * pi / 2:.12g})"
        net.driven(f"gen{k}", f"gen{k}", "pgnd", f"{envelope}*({wave})", "generator")
        net.r(f"gen{k}", f"gen{k}", f"sh{k}", case.drive_ohm, "generator_ohm")
        net.r(
            f"shunt{k}",
            f"sh{k}",
            f"cj{k}" if not case.jumper else f"tk{k}",
            case.shunt_ohm,
            "shunt",
        )


def emit_board(net, case):
    emit_supplies(net, case)
    emit_star(net, case)
    emit_traces(net, case)
    coil = emit_tank(net, case)
    if case.drive:
        emit_external_drive(net, case)
        if not case.jumper:
            for k in range(4):
                net.r(f"idle{k}", f"tk{k}", "star", 1e4, "star_divider")
    for i, (node, kind) in enumerate(case.probes):
        emit_probe(net, str(i), node, kind)
    net.r("obsb", "b_obs", "pgnd", 1e6, "pdn")
    net.r("datb", "b_dat", "pgnd", 1e6, "pdn")
    net.c("obsb", "b_obs", "pgnd", 2e-12, "trace_field")
    net.c("datb", "b_dat", "pgnd", 15e-12 if case.aggressor else 2e-12, "trace_field")
    return coil
