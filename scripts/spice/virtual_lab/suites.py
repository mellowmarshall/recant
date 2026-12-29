from dataclasses import replace

from .campaign import AS_DRAWN, DIR_BIAS, autonomous, calibration, drive_case, pair_mode

CORNERS = ("TT", "SS", "FF")
PASSIVE = (("tk0", "passive"),)
ACTIVE = (("tk0", "active"),)
OBSERVE = (("b_obs", "passive"),)


def calibrate(paths):
    from .campaign import BIAS

    out = [calibration(c, BIAS[c], "std") for c in CORNERS]
    return out + [
        calibration(c, {**DIR_BIAS, "drive_ohm": 20.0}, "dir") for c in CORNERS
    ]


def baseline(paths):
    return [autonomous(paths, c, "base") for c in CORNERS] + [
        autonomous(paths, c, "drawn", **AS_DRAWN) for c in CORNERS
    ]


def probing(paths):
    out = []
    for corner in CORNERS:
        out.append(autonomous(paths, corner, "probe_active", probes=ACTIVE))
        out.append(autonomous(paths, corner, "probe_passive", probes=PASSIVE))
        out.append(
            autonomous(paths, corner, "probe_chip", probes=OBSERVE, observer=True)
        )
    return out


def probe_fixes(paths):
    everywhere = tuple((f"tk{k}", "passive") for k in range(4))
    matched = PASSIVE + tuple((f"tk{k}", "dummy") for k in (1, 2, 3))
    one = tuple((f"tk{k}", "active") for k in range(4))
    absorbed = autonomous(paths, "TT", "fix_retrim", probes=PASSIVE)
    return [
        autonomous(paths, "TT", "fix_four_passive", probes=everywhere),
        autonomous(paths, "TT", "fix_dummies", probes=matched),
        autonomous(paths, "TT", "fix_four_active", probes=one),
        replace(absorbed, trim_code=(0, 15, 15, 15)),
    ]


def coupled(paths):
    out = [pair_mode(paths, c, "pair") for c in CORNERS]
    return out + [
        pair_mode(paths, "TT", "pair_passive", probes=PASSIVE),
        pair_mode(paths, "TT", "pair_active", probes=ACTIVE),
    ]


def package(paths):
    out = []
    for corner in CORNERS:
        out.append(
            autonomous(
                paths,
                corner,
                "pkg_long",
                wire_mm=3.0,
                trace_mm=30.0,
                aggressor=True,
                aggressor_s=2.0e-6,
            )
        )
    out.append(
        autonomous(
            paths,
            "FF",
            "pkg_epad",
            wire_mm=3.0,
            trace_mm=30.0,
            aggressor=True,
            aggressor_s=2.0e-6,
            epad=True,
        )
    )
    return out


def launch(paths):
    ideal = {
        "launch": "edge",
        "board_pdn": False,
        "ramp_s": 20e-9,
        "enable_s": 0.0,
        **AS_DRAWN,
    }
    slow = {"launch": "edge", "enable_s": 0.0, **AS_DRAWN}
    return [
        autonomous(paths, "TT", "edge_ideal", **ideal),
        autonomous(paths, "TT", "edge_board", cycles=8, **slow),
        autonomous(paths, "TT", "star_settled", star_settled_v=0.789, **AS_DRAWN),
        autonomous(paths, "SS", "star_settled", star_settled_v=0.80, **AS_DRAWN),
        autonomous(paths, "FF", "star_settled", star_settled_v=0.749, **AS_DRAWN),
    ]


def edges(paths):
    return [
        autonomous(
            paths,
            "TT",
            f"edge_{int(ramp * 1e9)}ns",
            launch="edge",
            enable_s=0.0,
            ramp_s=ramp,
            cycles=12,
            **AS_DRAWN,
        )
        for ramp in (100e-9, 300e-9, 1.0e-6)
    ] + [
        autonomous(
            paths, "TT", "edge_long", launch="edge", enable_s=0.0, cycles=36, **AS_DRAWN
        ),
        autonomous(paths, "TT", "late_enable", enable_s=25.0e-6, **AS_DRAWN),
        autonomous(paths, "SS", "late_enable", enable_s=25.0e-6, **AS_DRAWN),
        autonomous(paths, "FF", "late_enable", enable_s=25.0e-6, **AS_DRAWN),
    ]


def star_window(paths):
    held = {k: v for k, v in AS_DRAWN.items() if k != "park"}
    return [
        autonomous(
            paths,
            "TT",
            f"star_{'m' if mv < 0 else 'p'}{abs(mv)}mV",
            star_settled_v=0.9 + mv * 1e-3,
            **held,
        )
        for mv in (-30, -60, -110, 60)
    ]


def park_only(paths):
    free = {"star_drive_ohm": 0.0, "star_release_s": 0.0}
    settled = {"TT": 0.789, "SS": 0.80, "FF": 0.749}
    return [
        autonomous(paths, c, "star_park_only", star_settled_v=settled[c], **free)
        for c in CORNERS
    ]


def light_star(paths):
    return [autonomous(paths, c, "star_10M", star_ohm=1.0e7) for c in CORNERS]


def ready(paths):
    late = [autonomous(paths, c, "ready", enable_s=25.0e-6) for c in CORNERS]
    return late + [
        autonomous(paths, c, "ready_hard_star", star_release_s=0.0) for c in CORNERS
    ]


def faults(paths):
    return [
        autonomous(paths, "FF", "io_shorted", vio=0.0),
        autonomous(paths, "FF", "io_floating", vio=0.0, vio_ohm=1e6),
        autonomous(paths, "TT", "low_q", coil_loss=6.0),
        autonomous(paths, "TT", "air", kind="air"),
        autonomous(paths, "TT", "toroid", kind="toroid67"),
    ]


def settle(paths):
    long = {"cycles": 60}
    return [
        autonomous(paths, "TT", "long_base", **long),
        autonomous(paths, "TT", "long_active", probes=ACTIVE, **long),
        autonomous(paths, "TT", "long_passive", probes=PASSIVE, **long),
        pair_mode(paths, "TT", "long_pair_active", probes=ACTIVE, **long),
    ]


def unsynced(paths):
    base = drive_case("TT", 1.0e6)
    return [
        replace(
            base, tag=f"async_{int(100 * shift)}", enable_s=base.enable_s + shift * 1e-6
        )
        for shift in (0.25, 0.5, 0.75)
    ]


def tolerance(paths):
    return [
        autonomous(paths, "TT", "tol_tight", steps=400, options="trtol=7 reltol=3e-5"),
        autonomous(paths, "TT", "tol_gear", steps=400, method="gear"),
    ]


def drift(paths):
    return [
        autonomous(paths, "TT", "drift_cold", temp=-40.0),
        autonomous(paths, "TT", "drift_hot", temp=125.0),
    ]


def reversal(paths):
    out = []
    for corner in CORNERS:
        case = autonomous(
            paths, corner, "dir", bias=DIR_BIAS, group="dir", cycles=14.5, steps=250
        )
        out.append(replace(case, reverse_s=case.enable_s + 6.1e-6))
    return out


def reversal_fix(paths):
    out = []
    for case in reversal(paths):
        trim = list(case.board_trim_pf)
        gap = round(trim[3] - trim[1], 3)
        trim[3] = trim[1]
        out.append(
            replace(
                case,
                tag=case.tag.replace("dir_", "dir_matched_"),
                board_trim_pf=tuple(trim),
                core_match_pf=(0.0, 0.0, 0.0, gap),
            )
        )
    return out


def reversal_hot(paths):
    hot = next(c for c in reversal_fix(paths) if c.corner == "FF")
    return [replace(hot, tag=f"dir_hot_{int(100 * v)}", vdd=v) for v in (1.6, 1.7, 1.8)]


def reversal_phase(paths):
    out = []
    for case in reversal_fix(paths):
        if case.corner == "FF":
            case = replace(case, vdd=1.6)
        for shift in (0.2, 0.4, 0.6, 0.8):
            tag = case.tag.replace("dir_matched_", f"dir_late{int(shift * 1000)}ns_")
            out.append(replace(case, tag=tag, reverse_s=case.reverse_s + shift * 1e-6))
    return out


def external(paths):
    return [drive_case(c, f) for c in CORNERS for f in (2.0e6, 1.0e6, 0.5e6)]


SUITES = {
    "calibrate": calibrate,
    "baseline": baseline,
    "probing": probing,
    "probe_fixes": probe_fixes,
    "coupled": coupled,
    "package": package,
    "launch": launch,
    "faults": faults,
    "reversal": reversal,
    "external": external,
    "drift": drift,
    "settle": settle,
    "edges": edges,
    "ready": ready,
    "unsynced": unsynced,
    "reversal_phase": reversal_phase,
    "reversal_hot": reversal_hot,
    "tolerance": tolerance,
    "light_star": light_star,
    "park_only": park_only,
    "reversal_fix": reversal_fix,
    "star_window": star_window,
}
