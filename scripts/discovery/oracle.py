from dataclasses import dataclass
import json
from math import isfinite, isclose

import numpy as np

from circuit import execute, index
from stages import groups
from r4lal import MAX_RESIDUAL_PCT, VDD, RAMP_NS, WIRE_FF
from collections import Counter

CELL = "R4LAL_2W_SYMBOL"
SCHEMA = "recant.asta_char.v1"


def calibration(trace, wires):
    ramp = RAMP_NS * 1e-9
    rises = 5 * wires
    cap = sum(trace["rise_ff"]) * 1e-15 / rises
    trap = trace["trap_fj"] * 1e-15 / rises
    adiab = trace["energy_fj"] * 1e-15 / rises - trap
    return dict(
        schema_version=SCHEMA,
        pdk="gf180",
        corner="TT",
        temp_c=27,
        vdd_v=VDD,
        f_clk_hz=1 / (4 * ramp),
        t_ramp_s=ramp,
        status="PASS",
        verified=True,
        cells=[
            dict(
                name=CELL,
                c_eff_f=cap,
                r_on_ohm=adiab * ramp / (cap * VDD) ** 2,
                e_adiab_j=adiab,
                e_nonadiab_j=trap,
                ledger_residual_pct=trace["residual_pct"],
            )
        ],
    )


def numeric(value, low, high):
    if (
        type(value) not in (int, float)
        or not isfinite(value)
        or not low <= value <= high
    ):
        raise ValueError(f"invalid calibration {value}")
    return value


def unique(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("duplicate ASTA key")
    if obj.get("status", "PASS") != "PASS" or obj.get("verified", True) is not True:
        raise ValueError("failed characterization")
    return obj


def read_asta(path):
    data = json.loads(path.read_text(), object_pairs_hook=unique)
    if data["schema_version"] != SCHEMA or not data["cells"]:
        raise ValueError("invalid ASTA frame")
    v = numeric(data["vdd_v"], 0.1, 6)
    ramp = numeric(data["t_ramp_s"], 1e-12, 1e-3)
    numeric(data["f_clk_hz"], 1, 1e12)
    cells = {}
    for c in data["cells"]:
        name = c["name"]
        if not isinstance(name, str) or not name.strip() or name in cells:
            raise ValueError("invalid cell name")
        numeric(c["ledger_residual_pct"], 0, MAX_RESIDUAL_PCT)
        r = numeric(c["r_on_ohm"], 0.1, 1e6)
        cap = numeric(c["c_eff_f"], 1e-18, 1e-10)
        numeric(c["e_nonadiab_j"], 0, 1e-8)
        e = numeric(c["e_adiab_j"], 1e-25, 1e-8)
        if not isclose(e, r * (cap * v) ** 2 / ramp, rel_tol=0.01):
            raise ValueError("inconsistent RC energy")
        cells[name] = c
    return data, cells


def load_oracle(path, reference=None):
    frame, cells = read_asta(path)
    if (frame["pdk"], frame["corner"], frame["temp_c"], frame["vdd_v"]) != (
        "gf180",
        "TT",
        27,
        VDD,
    ):
        raise ValueError("operating point mismatch")
    if not isclose(frame["t_ramp_s"], RAMP_NS * 1e-9) or not isclose(
        frame["f_clk_hz"], 1 / (4 * RAMP_NS * 1e-9)
    ):
        raise ValueError("clock mismatch")
    cell = cells[CELL]
    oracle = Oracle(
        cell["c_eff_f"] * 1e15, cell["e_adiab_j"] * 1e15, cell["e_nonadiab_j"] * 1e15
    )
    if reference is None:
        reference = json.loads(path.with_name("base-relu.json").read_text())
    oracle.validate(reference)
    return oracle


def distribution(kind, n):
    if kind == "mac":
        words = np.random.default_rng(413).integers(
            0, 1 << n, (1024, 3), dtype=np.uint32
        )
    else:
        x = np.arange(1 << n, dtype=np.uint32)
        words = np.column_stack((x, x * 0))
    return np.array(
        [word >> i & 1 for word in words.T for i in range(n)], dtype=np.uint8
    )


@dataclass(frozen=True)
class Oracle:
    cap: float
    adiab: float
    trap: float

    def validate(self, reference):
        holdout = [r for r in reference["traces"] if tuple(r["input"]) != (0, 0)]
        if {r["input"][0] >> 7 for r in holdout} != {0, 1}:
            raise ValueError("both ReLU branches required for calibration")
        rises = 5 * 16
        measured = []
        for row in holdout:
            numeric(row["residual_pct"], 0, MAX_RESIDUAL_PCT)
            measured.append(
                (sum(row["rise_ff"]), row["energy_fj"] - row["trap_fj"], row["trap_fj"])
            )
        for label, fitted, samples in zip(
            ("load", "net energy", "weak device work"),
            (self.cap, self.adiab, self.trap),
            zip(*measured),
            strict=True,
        ):
            if not 0.99 * min(samples) <= fitted * rises <= 1.01 * max(samples):
                raise ValueError(f"{label} outside the held-out GF180 ReLU range")

    def score(self, circuit, inputs):
        banks = list(groups(circuit))
        states = list(inputs) + [np.zeros(inputs.shape[1], dtype=np.uint8)] * (
            circuit.wires - circuit.inputs
        )
        phase = np.zeros((4, inputs.shape[1]))
        units = trap_units = 0.0
        count = 0
        fan_cap = (self.cap - WIRE_FF) / 4
        if fan_cap <= 0:
            raise ValueError("cell load below explicit wire capacitance")
        for stage in range(2 * len(banks) + 1):
            pulses = 1 if stage == 2 * len(banks) else 2
            base = pulses * circuit.wires
            clock = phase[(stage + circuit.phase) % 4]
            clock += base * self.cap
            units += base
            trap_units += base
            count += circuit.wires
            if stage % 2:
                bank = banks[stage // 2]
                fan = Counter(index(p) for g in bank for p in g.pins[:-1])
                for g in bank:
                    if g.op == "CX":
                        count += 1
                    if g.op != "CCX":
                        continue
                    count += 3
                    primary = max(g.pins[:2], key=lambda p: fan[index(p)])
                    enabled = states[index(primary)] ^ int(primary < 0)
                    clock += pulses * fan_cap * enabled
                    fraction = enabled.mean() * pulses
                    units += fraction * ((1 + fan_cap / self.cap) ** 2 - 1)
                    trap_units += fraction * fan_cap / self.cap
                states = execute(states, bank, 1)
        variances = phase.var(axis=1)
        adiab = self.adiab * units
        trap = self.trap * trap_units
        j = adiab + trap + variances.mean() + count
        return dict(
            **circuit.counts(),
            J_fj=float(j),
            variance_ff2=float(variances.mean()),
            phases_ff2=variances.tolist(),
            adiabatic_fj=float(adiab),
            trap_fj=float(trap),
            area_symbols=count,
            samples=inputs.shape[1],
            stages=2 * len(banks),
        )
