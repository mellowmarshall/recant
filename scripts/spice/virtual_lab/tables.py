import json
from math import log2

import numpy as np


def num(value, digits=2):
    if value is None:
        return "—"
    if isinstance(value, bool):
        return "yes" if value else "no"
    return f"{value:.{digits}f}" if isinstance(value, float) else str(value)


def table(header, rows):
    out = [
        "| " + " | ".join(header) + " |",
        "| " + " | ".join("---" for _ in header) + " |",
    ]
    return "\n".join(
        out
        + [
            "| "
            + " | ".join(num(c) if not isinstance(c, str) else c for c in row)
            + " |"
            for row in rows
        ]
    )


def verdict(result):
    if "error" in result:
        return "NO RESULT"
    failed = [name for name, ok in result.get("verdicts", {}).items() if not ok]
    return "PASS" if result.get("passed") else f"FAIL: {', '.join(failed)}"


def energy_row(result):
    energy = result.get("energy", {})
    steady = result.get("steady", {})
    logic = result.get("logic", {})
    return [
        result["tag"],
        verdict(result),
        num(result.get("freq_MHz"), 4),
        num(result.get("slips")),
        num(energy.get("E_bat_fJ"), 1),
        num(energy.get("E_io_fJ"), 1),
        num(energy.get("E_total_fJ"), 1),
        num(energy.get("residual_pct"), 4),
        num(energy.get("residual_bat_pct"), 4),
        num(
            max(map(abs, result["phase_error_deg"]))
            if result.get("phase_error_deg")
            else None,
            1,
        ),
        f"{num(logic.get('word_errors'))}/{num(logic.get('words'))}",
        f"{num(logic.get('bad_rails'))}/{num(logic.get('rail_checks'))}",
        num(logic.get("worst_rail_mV"), 1),
        num(steady.get("pad_min_mV"), 1),
        num(steady.get("plate_min_mV"), 1),
    ]


ENERGY_HEAD = [
    "Run",
    "Result",
    "MHz",
    "Slips",
    "E_bat fJ/MAC",
    "VDD_IO fJ/MAC",
    "Total fJ/MAC",
    "Residual %",
    "Residual / E_bat %",
    "Max phase error °",
    "Word errors",
    "Bad rails",
    "Worst rail mV",
    "Pad min mV",
    "Plate min mV",
]


def stress_row(result):
    start, steady = result.get("startup", {}), result.get("steady", {})
    return [
        result["tag"],
        verdict(result),
        num(start.get("bounce_peak_mV"), 1),
        num(steady.get("bounce_peak_mV"), 1),
        num(start.get("pad_min_mV"), 1),
        num(start.get("pad_max_mV"), 1),
        num(start.get("esd_inject_mA"), 4),
        num(steady.get("esd_inject_mA"), 4),
        num(start.get("well_drop_mV"), 1),
        num(max(start.get("sub_rise_mV", 0), steady.get("sub_rise_mV", 0)), 1),
        num(start.get("vdd_min_V"), 3),
    ]


STRESS_HEAD = [
    "Run",
    "Result",
    "Start bounce mV",
    "Run bounce mV",
    "Pad min mV",
    "Pad max mV",
    "Start ESD mA",
    "Run ESD mA",
    "Well drop mV",
    "Sub rise mV",
    "VDD min V",
]


MARGINS = (
    ("Ground bounce mV", "bounce_peak_mV", max),
    ("Pad minimum mV", "pad_min_mV", min),
    ("Pad maximum mV", "pad_max_mV", max),
    ("ESD current mA", "esd_inject_mA", max),
    ("Well drop mV", "well_drop_mV", max),
    ("Substrate rise mV", "sub_rise_mV", max),
    ("MIM plate minimum mV", "plate_min_mV", min),
)


def margin_rows(results):
    rows = []
    for phase in ("startup", "steady"):
        for label, key, worst in MARGINS:
            seen = [(r[phase][key], r["tag"]) for r in results if r.get(phase)]
            if seen:
                value, tag = worst(seen)
                rows.append([label, phase, num(value, 4 if "mA" in label else 1), tag])
    return rows


def record_table(rows):
    head = list(dict.fromkeys(key for row in rows for key in row))
    return table(head, [[cell(row.get(key)) for key in head] for row in rows])


def cell(value):
    if isinstance(value, float):
        return f"{value:.6g}"
    return num(value)


def adiabatic_fit(energy):
    rows = np.array([[f * 1e-6, 1.0, 1e6 / f] for f in energy])
    return np.linalg.solve(rows, np.array(list(energy.values())))


def slope_rows(results):
    out = []
    corners = sorted({r["case"]["corner"] for r in results if "drive" in r})
    for corner in corners:
        points = {
            r["case"]["freq_hz"]: r
            for r in results
            if r["tag"].startswith("ext_")
            and "drive" in r
            and r["case"]["corner"] == corner
        }
        if not {0.5e6, 1.0e6, 2.0e6} <= set(points):
            continue
        true = {f: points[f]["drive"]["true_core_fJ"] for f in points}
        bench = {f: points[f]["drive"]["bench_fJ"] for f in points}
        low = log2(true[1.0e6] / true[0.5e6])
        high = log2(true[2.0e6] / true[1.0e6])
        bench_high = log2(bench[2.0e6] / bench[1.0e6])
        ramp, fixed, leak = adiabatic_fit({f: bench[f] for f in (0.5e6, 1.0e6, 2.0e6)})
        ok = all(points[f]["passed"] for f in points)
        out.append(
            [
                corner,
                *(num(true[f], 1) for f in (0.5e6, 1.0e6, 2.0e6)),
                num(low, 3),
                num(high, 3),
                num(bench_high, 3),
                num(float(ramp), 1),
                num(float(fixed), 1),
                num(float(leak), 1),
                "yes" if ok else "no",
            ]
        )
    return out


SLOPE_HEAD = [
    "Corner",
    "0.5 MHz fJ/MAC",
    "1 MHz fJ/MAC",
    "2 MHz fJ/MAC",
    "Slope 0.5→1",
    "Slope 1→2",
    "Bench slope 1→2",
    "A fJ/MHz",
    "C fJ",
    "L fJ·MHz",
    "Logic pass",
]


def collect(out_dir):
    results = []
    for path in sorted(out_dir.glob("*.json")):
        data = json.loads(path.read_text())
        if isinstance(data, dict) and "case" in data:
            results.append(data)
    return results
