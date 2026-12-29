import json
from dataclasses import asdict, dataclass
from math import cos, cosh, hypot, pi, sin, sinh, sqrt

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
EM3D_FIELDS = ("l_h", "r_ac_ohm", "r_dc_ohm", "c_p_f", "q_eff", "f_srf_hz")


class CoilRecordError(ValueError):
    pass


def select_record(document, coil_id):
    if not isinstance(document, dict) or document.get("schema_version") != EM3D_SCHEMA:
        raise CoilRecordError(f"schema_version must be {EM3D_SCHEMA}")
    if "entries" not in document:
        if coil_id is not None and document.get("coil_id") != coil_id:
            raise CoilRecordError(f"the record is not coil {coil_id}")
        if document.get("verified_by_exact_pde") is not True:
            raise CoilRecordError("verified_by_exact_pde must be true")
        return document
    entries = document["entries"]
    if not isinstance(entries, list) or not all(isinstance(e, dict) for e in entries):
        raise CoilRecordError("entries must be a list of objects")
    wound = [e for e in entries if e.get("domain") == EM3D_DOMAIN]
    if coil_id is not None:
        wound = [e for e in wound if e.get("coil_id") == coil_id]
        if len(wound) != 1:
            raise CoilRecordError(
                f"coil {coil_id} matches {len(wound)} {EM3D_DOMAIN} entries"
            )
    verified = [e for e in wound if e.get("verified_by_exact_pde") is True]
    if len(verified) != 1:
        names = [e.get("coil_id") for e in verified]
        raise CoilRecordError(
            f"{len(verified)} verified {EM3D_DOMAIN} entries {names}: select one with coil_id"
        )
    return verified[0]


def from_em3d(path, temp_c, coil_id=None):
    record = select_record(json.loads(path.read_text()), coil_id)
    values = {}
    for key in EM3D_FIELDS:
        value = record.get(key)
        if (
            isinstance(value, bool)
            or not isinstance(value, (int, float))
            or not 0 < value < float("inf")
        ):
            raise CoilRecordError(f"{key} must be a positive finite number")
        values[key] = float(value)
    if values["r_ac_ohm"] < values["r_dc_ohm"]:
        raise CoilRecordError("r_ac_ohm is below r_dc_ohm")
    srf = 1 / (2 * pi * sqrt(values["l_h"] * values["c_p_f"]))
    if abs(srf / values["f_srf_hz"] - 1) > 0.05:
        raise CoilRecordError(f"f_srf_hz disagrees with l_h and c_p_f: {srf:.6g} Hz")
    reactance = OMEGA * values["l_h"]
    excess = 1 / values["q_eff"] - values["r_ac_ohm"] / reactance
    if excess < -0.05 / values["q_eff"]:
        raise CoilRecordError("q_eff is higher than r_ac_ohm permits")
    rcore = reactance / excess if excess > 1e-3 / values["q_eff"] else 1e15
    reference = float(record.get("temp_c", 27))
    rac = values["r_ac_ohm"] + values["r_dc_ohm"] * 0.00393 * (temp_c - reference)
    turns = float(record.get("turns", 1))
    return Coil(
        "em3d", temp_c, turns, values["l_h"], rac, rcore, values["c_p_f"], 0.95, 0.0
    )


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
