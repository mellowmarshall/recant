import json
from dataclasses import asdict, dataclass
from math import cos, cosh, hypot, isfinite, pi, sin, sinh, sqrt
from pathlib import Path

MU0 = 4e-7 * pi
EPS0 = 8.8541878128e-12
OMEGA = 2 * pi * 1e6


@dataclass(frozen=True)
class Coil:
    kind: str
    temp_c: float
    turns: float
    l_h: float
    rac_ohm: float
    rcore_ohm: float
    cp_f: float
    swing_ref_v: float
    hysteresis: float

    @property
    def srf_hz(self):
        return 1.0 / (2 * pi * sqrt(self.l_h * self.cp_f))

    @property
    def port_q(self):
        y = (
            1 / complex(self.rac_ohm, OMEGA * self.l_h)
            + 1 / self.rcore_ohm
            + 1j * OMEGA * self.cp_f
        )
        z = 1 / y
        return z.imag / z.real

    def record(self):
        return {**asdict(self), "srf_hz": self.srf_hz, "port_q": self.port_q}


def litz_rac(temp_c, turns, strands, strand_m, pitch_m, turn_m, layers):
    rho = 1.7241e-8 * (1 + 0.00393 * (temp_c - 20))
    delta = sqrt(2 * rho / (OMEGA * MU0))
    length = (turns * turn_m + 0.04) * 1.04
    rdc = length * rho / (strands * pi * (strand_m / 2) ** 2)
    h = strand_m * sqrt(pi) / 2
    a = h / delta * sqrt(h * sqrt(strands) / pitch_m)
    skin = a * (sinh(2 * a) + sin(2 * a)) / (cosh(2 * a) - cos(2 * a))
    prox = (
        2 * a * (layers**2 * strands - 1) / 3 * (sinh(a) - sin(a)) / (cosh(a) + cos(a))
    )
    return rdc * (skin + prox)


def interpolate(table, x):
    points = sorted(table.items())
    if x <= points[0][0]:
        return points[0][1]
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        if x <= x1:
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0)
    return points[-1][1]


def rm8(temp_c, turns=48.0):
    mu_i = interpolate({-55: 900, -40: 1000, 27: 1500, 125: 1690}, temp_c)
    area, path, gap = 64e-6, 0.038, 0.001
    mu_e = 1 / (1 / mu_i + gap / path)
    l_h = MU0 * area * turns**2 * mu_e / path
    rac = litz_rac(temp_c, turns, 30, 39.9e-6, 0.00035, 0.042, 2)
    cp = 1.2e-12 + EPS0 * 2.1 * 0.042 * 0.0084 * (turns / 48.0) / 0.00035 / 3
    steinmetz_q = pi * 1e6 * 0.05**2 / (MU0 * 1500 * 475e3)
    core_q = steinmetz_q * mu_i / mu_e
    return Coil("rm8", temp_c, turns, l_h, rac, OMEGA * l_h * core_q, cp, 0.95, 0.02)


def air(temp_c, turns=78.0):
    pitch, diameter = 0.0009, 0.050
    radius_mm = diameter * 500
    l_uh = radius_mm**2 * turns**2 / 25.4 / (9 * radius_mm + 10 * turns * pitch * 1000)
    l_h = l_uh * 1e-6 * (1 + 7.5e-6 * (temp_c - 27))
    rac = litz_rac(temp_c, turns, 100, 39.9e-6, pitch, hypot(pi * diameter, pitch), 1)
    return Coil("air", temp_c, turns, l_h, rac, 1e15, 2.85e-12, 0.95, 0.0)


def toroid67(temp_c, turns=84.0):
    l_h = 24e-9 * (38.16 / 40) * turns**2 * (1 + 0.0005 * (temp_c - 27))
    rac = 0.98121 * turns / 84.0 * (1 + 0.0039 * (temp_c - 27))
    return Coil(
        "toroid67",
        temp_c,
        turns,
        l_h,
        rac,
        OMEGA * l_h * 38.16 / 0.47,
        1.5874e-12,
        0.95,
        0.02,
    )


DESIGNS = {"rm8": (rm8, 48.0), "air": (air, 78.0), "toroid67": (toroid67, 84.0)}


def wind(kind, temp_c, target_h):
    design, base = DESIGNS[kind]
    low, high = 0.2 * base, 4.0 * base
    for _ in range(60):
        mid = (low + high) / 2
        if design(27, mid).l_h < target_h:
            low = mid
        else:
            high = mid
    return design(temp_c, float(round(high)))


EM3D_SCHEMA = "recant.em3d_resonator.v1"
EM3D_DOMAIN = "wound_coil_1mhz"
EM3D_FIELDS = (
    "f_hz",
    "l_h",
    "r_ac_ohm",
    "r_dc_ohm",
    "c_p_f",
    "q_eff",
    "f_srf_hz",
    "q_thermal_derated",
)
EM3D_BUNDLES = ("entries", "resonators")
Q_BASES = ("port_with_cp", "winding_before_cp")
TARGET_HZ = 1.0e6
FREQ_TOLERANCE = 1e-3
SOLVER_ERR_LIMIT_PCT = 5.0
LOSSLESS_OHM = 1e15


class CoilRecordError(ValueError):
    pass


def number(record, key, lowest=0.0, strict=True):
    value = record.get(key)
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise CoilRecordError(f"{key} must be a number")
    if not isfinite(value) or value < lowest or (strict and value == lowest):
        raise CoilRecordError(f"{key} is out of range: {value}")
    return float(value)


def record_id(record):
    names = {record[key] for key in ("id", "coil_id") if key in record}
    if len(names) > 1:
        raise CoilRecordError(f"id and coil_id disagree: {sorted(names)}")
    return names.pop() if names else None


def select_record(document, coil_id=None):
    if not isinstance(document, dict) or document.get("schema_version") != EM3D_SCHEMA:
        raise CoilRecordError(f"schema_version must be {EM3D_SCHEMA}")
    bundles = [key for key in EM3D_BUNDLES if key in document]
    if len(bundles) > 1:
        raise CoilRecordError(f"use only one of {bundles}")
    pool = document[bundles[0]] if bundles else [document]
    if not isinstance(pool, list) or not all(isinstance(e, dict) for e in pool):
        raise CoilRecordError(f"{bundles[0]} must be a list of objects")
    names = [record_id(e) for e in pool]
    if coil_id is not None:
        pool = [e for e, name in zip(pool, names) if name == coil_id]
    wound = [e for e in pool if e.get("domain") == EM3D_DOMAIN]
    verified = [e for e in wound if e.get("verified_by_exact_pde") is True]
    if len(wound) != 1 and coil_id is not None or len(verified) != 1:
        raise CoilRecordError(
            f"need one verified {EM3D_DOMAIN} record: found {len(pool)} candidates, "
            f"{len(wound)} in the domain, {len(verified)} verified "
            f"{[record_id(e) for e in verified]}"
        )
    return verified[0]


def read_document(path):
    return json.loads(Path(path).read_text())


def verified_ids(path):
    document = read_document(path)
    pool = next((document[k] for k in EM3D_BUNDLES if k in document), [document])
    return [
        record_id(e)
        for e in pool
        if e.get("domain") == EM3D_DOMAIN and e.get("verified_by_exact_pde") is True
    ]


def core_loss_ohm(omega, l_h, rac_ohm, cp_f, q_eff):
    series = 1 / complex(rac_ohm, omega * l_h)
    excess = (-series.imag - omega * cp_f) / q_eff - series.real
    if excess < -0.01 * series.real:
        raise CoilRecordError("q_eff is higher than r_ac_ohm permits")
    return 1 / excess if excess > 1e-6 * series.real else LOSSLESS_OHM


def from_em3d(path, temp_c, coil_id=None):
    record = select_record(read_document(path), coil_id)
    f_hz, l_h, rac, rdc, cp_f, q_eff, f_srf, _ = (
        number(record, k) for k in EM3D_FIELDS
    )
    if abs(f_hz / TARGET_HZ - 1) > FREQ_TOLERANCE:
        raise CoilRecordError(f"f_hz must be {TARGET_HZ:.6g}: {f_hz:.6g}")
    if number(record, "solver_err_pct", strict=False) > SOLVER_ERR_LIMIT_PCT:
        raise CoilRecordError(f"solver_err_pct is above {SOLVER_ERR_LIMIT_PCT}")
    if rac < rdc:
        raise CoilRecordError("r_ac_ohm is below r_dc_ohm")
    srf = 1 / (2 * pi * sqrt(l_h * cp_f))
    if abs(srf / f_srf - 1) > 0.05:
        raise CoilRecordError(f"f_srf_hz disagrees with l_h and c_p_f: {srf:.6g} Hz")
    omega = 2 * pi * f_hz
    if "q_winding" in record:
        winding = omega * l_h / rac
        if abs(number(record, "q_winding") / winding - 1) > 0.01:
            raise CoilRecordError(
                f"q_winding disagrees with l_h and r_ac_ohm: {winding:.6g}"
            )
    basis = record.get("q_eff_basis")
    if basis not in Q_BASES:
        raise CoilRecordError(f"q_eff_basis must be one of {Q_BASES}")
    seen_cp = cp_f if basis == "port_with_cp" else 0.0
    rcore = core_loss_ohm(omega, l_h, rac, seen_cp, q_eff)
    reference = number(record, "temp_c", -273.15) if "temp_c" in record else 27.0
    turns = float(record.get("design", {}).get("turns", record.get("turns", 1)))
    rac += rdc * 0.00393 * (temp_c - reference)
    return Coil("em3d", temp_c, turns, l_h, rac, rcore, cp_f, 0.95, 0.0)


def degrade(coil, factor):
    fields = asdict(coil)
    fields["rac_ohm"] *= factor
    fields["rcore_ohm"] /= factor
    return Coil(**fields)


def core_loss(net, tag, a, b, coil, share=1.0):
    ohm = coil.rcore_ohm / share
    if coil.rcore_ohm > 1e14:
        return
    if not coil.hysteresis:
        net.r(f"rc{tag}", a, b, ohm, "coil_core")
        return
    drop = f"(v({a})-v({b}))"
    slope = coil.hysteresis / coil.swing_ref_v
    net.conductance(
        f"rc{tag}", a, b, f"{drop}/{ohm:.9g}*(1+{slope:.6g}*abs{drop})", "coil_core"
    )


def emit_single(net, k, node, star, coil):
    net.inductor(f"t{k}", node, f"cz{k}", coil.l_h, "coil_field")
    net.r(f"t{k}", f"cz{k}", star, coil.rac_ohm, "coil_copper")
    net.c(f"t{k}", node, star, coil.cp_f, "coil_field")
    core_loss(net, f"t{k}", node, star, coil)


def emit_coupled(net, pair, node_a, node_b, star, coil, coupling, interwinding_f):
    a, b = pair
    net.inductor(f"t{a}", node_a, f"cz{a}", coil.l_h, "coil_field")
    net.r(f"t{a}", f"cz{a}", star, coil.rac_ohm, "coil_copper")
    net.inductor(f"t{b}", star, f"cz{b}", coil.l_h, "coil_field")
    net.r(f"t{b}", f"cz{b}", node_b, coil.rac_ohm, "coil_copper")
    net.k(f"t{a}{b}", f"t{a}", f"t{b}", coupling, "coil_field")
    for k, node in ((a, node_a), (b, node_b)):
        net.c(f"t{k}", node, star, coil.cp_f, "coil_field")
        core_loss(net, f"t{k}", node, star, coil, share=1 / (1 + coupling))
    net.c(f"iw{a}{b}", node_a, node_b, interwinding_f, "coil_field")
