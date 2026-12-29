import argparse
import json

from .benches import BENCHES
from .energy import closes
from .engine import Paths
from .schedule import clean, load
from .tables import (
    ENERGY_HEAD,
    SLOPE_HEAD,
    STRESS_HEAD,
    collect,
    energy_row,
    margin_rows,
    num,
    record_table,
    slope_rows,
    stress_row,
    table,
    verdict,
)

GROUPS = (
    ("Calibration", ("cal_",)),
    ("Baseline with the launch fix", ("base_",)),
    ("As drawn, without the launch fix", ("drawn_",)),
    ("Probe loading", ("probe_",)),
    ("Probe fixes", ("fix_",)),
    ("Coupled two-coil tank", ("pair_",)),
    ("Launch and star node", ("edge_", "star_", "late_", "ready_")),
    ("Coils and supply faults", ("low_q", "air_", "toroid", "drift_", "io_", "tol_")),
    ("Package stress", ("pkg_",)),
    ("Direction reversal", ("dir_",)),
    ("External drive", ("ext_", "async_")),
    ("Settling", ("long_",)),
    ("Endurance and constant data", ("endurance_", "all_zero_")),
    ("Engine 2 coils", ("em3d_",)),
)


def healthy(results):
    return [r for r in results if r.get("passed") and r["case"]["park"]]


def summary(results):
    books = [r["energy"] for r in results if r.get("energy")]
    return {
        "cases": len(results),
        "passed": sum(bool(r.get("passed")) for r in results),
        "endurance_verified": [
            r["tag"] for r in results if r.get("endurance_verified")
        ],
        "stability_failures": {
            r["tag"]: r["stability_failures"]
            for r in results
            if r.get("stability_failures")
        },
        "failed": {r["tag"]: verdict(r) for r in results if failed(r)},
        "no_result": [r["tag"] for r in results if "error" in r],
        "ledgers": len(books),
        "ledgers_over_limit": [
            r["tag"] for r in results if r.get("energy") and not closes(r["energy"])
        ],
        "max_residual_pct": max((b["residual_pct"] for b in books), default=None),
        "max_residual_bat_pct": max(
            (b["residual_bat_pct"] for b in books), default=None
        ),
        "analysis_sha256": sorted({r.get("analysis_sha256", "none") for r in results}),
    }


def failed(result):
    return not result.get("passed") and "error" not in result


def pick(results, prefixes):
    return [r for r in results if r["tag"].startswith(prefixes)]


def probe_shift(results):
    base = {
        r["case"]["corner"]: r
        for r in results
        if r["tag"].startswith("base_") and r.get("energy")
    }
    rows = []
    for r in pick(results, ("probe_", "fix_", "pair_passive", "pair_active")):
        ref = base.get(r["case"]["corner"])
        if r["tag"].startswith("pair_"):
            ref = next(
                (x for x in results if x["tag"] == f"pair_{r['case']['corner']}"), None
            )
        if not ref or not ref.get("energy"):
            continue
        if not r.get("energy"):
            rows.append([r["tag"], verdict(r), *["—"] * 8])
            continue
        e0, e1 = ref["energy"]["E_bat_fJ"], r["energy"]["E_bat_fJ"]
        t0, t1 = ref["energy"]["E_total_fJ"], r["energy"]["E_total_fJ"]
        rows.append(
            [
                r["tag"],
                verdict(r),
                num(1e6 * (r["freq_MHz"] / ref["freq_MHz"] - 1), 0),
                num(
                    max(
                        abs(a - b)
                        for a, b in zip(r["phase_error_deg"], ref["phase_error_deg"])
                    ),
                    2,
                ),
                num(e1, 1),
                num(100 * (e1 / e0 - 1), 2),
                num(r["energy"]["E_io_fJ"], 1),
                num(t1, 1),
                num(t1 / t0, 2),
                num(r["energy"]["io_uA"], 1),
            ]
        )
    return table(
        [
            "Run",
            "Result",
            "Δf ppm",
            "Phase shift °",
            "E_bat fJ/MAC",
            "ΔE_bat %",
            "VDD_IO fJ/MAC",
            "Total fJ/MAC",
            "Total / baseline",
            "VDD_IO µA",
        ],
        rows,
    )


def launch_table(results):
    rows = []
    for r in pick(results, ("base_", "drawn_", "edge_", "star_", "late_", "ready_")):
        idle, steady = r.get("idle", {}), r.get("steady", {})
        rows.append(
            [
                r["tag"],
                verdict(r),
                num(1e6 * r["case"]["ramp_s"], 2),
                num(1e6 * r["case"]["enable_s"], 1),
                num(r.get("launch_pulse")),
                num(idle.get("swing_V")),
                num(idle.get("pad_max_V")),
                num(idle.get("pilot_uA"), 0),
                num(idle.get("star_V"), 3),
                num(max(r["final_swing_V"]) if r.get("final_swing_V") else None),
                num(steady.get("pad_max_mV"), 0),
                num(r.get("slips")),
            ]
        )
    head = [
        "Run",
        "Result",
        "Ramp µs",
        "Enable µs",
        "Launch pulse",
        "Idle swing V",
        "Idle pad max V",
        "Idle pilot µA",
        "Idle star V",
        "Final swing V",
        "Run pad max mV",
        "Slips",
    ]
    return table(head, rows)


def settle_table(results):
    rows = []
    for r in pick(results, ("long_",)):
        late = r.get("late", {})
        errors = late.get("phase_error_deg")
        rows.append(
            [
                r["tag"],
                verdict(r),
                num(r.get("window_cycles")),
                num(r.get("slips")),
                num(late.get("freq_MHz"), 5),
                ", ".join(num(e, 2) for e in errors) if errors else "—",
                num(r.get("energy", {}).get("E_bat_fJ"), 1),
                num(late.get("energy"), 1),
            ]
        )
    return table(
        [
            "Run",
            "Result",
            "Cycles",
            "Slips",
            "Late MHz",
            "Late phase error °",
            "Early E_bat",
            "Late E_bat",
        ],
        rows,
    )


def direction_table(results):
    rows = []
    for r in pick(results, ("dir_",)):
        d = r.get("direction", {})
        worst = d.get("return_worst_rail_mV")
        rows.append(
            [
                r["tag"],
                verdict(r),
                num(r.get("rotation")),
                num(d.get("gate_events")),
                num(d.get("request_to_gate_ns"), 0),
                num(d.get("split_mV"), 0),
                num(d.get("s0_ratio"), 3),
                f"{num(d.get('forward_steps'))}/{num(d.get('reverse_steps'))}",
                str(d.get("home_words")),
                str(d.get("return_words")),
                num(d.get("returned_home")),
                num(worst, 1),
                num(r.get("slips")),
            ]
        )
    head = [
        "Run",
        "Result",
        "Launch rotation",
        "Gate events",
        "Request to gate ns",
        "P1−P3 mV",
        "S0/VDD",
        "Steps forward/reverse",
        "Measured start",
        "Measured return",
        "Returned",
        "Return worst rail mV",
        "Extra edges",
    ]
    return table(head, rows)


def bench_table(results):
    rows = []
    for r in results:
        d = r.get("drive")
        if not d or not r["tag"].startswith("ext_"):
            continue
        true = d["true_core_fJ"]
        cell = [r["tag"], num(true, 1), num(100 * (d["bench_fJ"] / true - 1), 2)]
        cell += [
            num(100 * (d["bench_skewed_fJ"][k] / true - 1), 1)
            for k in ("-1000", "-100", "100", "1000")
        ]
        rows.append(cell)
    return table(
        [
            "Run",
            "Core fJ/MAC",
            "Board error %",
            "Skew −1 ns %",
            "Skew −0.1 ns %",
            "Skew +0.1 ns %",
            "Skew +1 ns %",
        ],
        rows,
    )


def main():
    parser = argparse.ArgumentParser()
    Paths.add_arguments(parser)
    paths = Paths.from_args(parser.parse_args())
    results = collect(paths.out)
    parts = []
    for title, prefixes in GROUPS:
        rows = pick(results, prefixes)
        if rows:
            parts += [
                f"## {title}",
                table(ENERGY_HEAD, [energy_row(r) for r in rows]),
                table(STRESS_HEAD, [stress_row(r) for r in rows]),
            ]
    parts += [
        "## Launch states",
        launch_table(results),
        "## Settling over 60 cycles",
        settle_table(results),
    ]
    parts += [
        "## Probe shift against the same corner",
        probe_shift(results),
        "## Reversal events",
        direction_table(results),
    ]
    parts += [
        "## External drive slope",
        table(SLOPE_HEAD, slope_rows(results)),
        "## Bench energy error",
        bench_table(results),
    ]
    parts += [
        "## Worst case over every run",
        table(["Quantity", "Phase", "Worst", "Run"], margin_rows(results)),
        "## Worst case, fixed launch, all checks passed",
        table(["Quantity", "Phase", "Worst", "Run"], margin_rows(healthy(results))),
    ]
    for name in BENCHES:
        rows = load(paths, name)
        if rows:
            parts += [f"## Bench {name}", record_table(rows)]
    (paths.out.parent / "tables.md").write_text("\n\n".join(parts) + "\n")
    (paths.out.parent / "results.json").write_text(json.dumps(clean(results), indent=1))
    print(json.dumps(clean(summary(results)), indent=1))


if __name__ == "__main__":
    main()
