import argparse
import json

from .engine import Paths
from .schedule import clean
from .tables import (
    ENERGY_HEAD,
    SLOPE_HEAD,
    STRESS_HEAD,
    collect,
    energy_row,
    num,
    slope_rows,
    stress_row,
    table,
    verdict,
)

GROUPS = (
    ("Baseline with the launch fix", ("base_",)),
    ("As drawn, without the launch fix", ("drawn_",)),
    ("Probe loading", ("probe_",)),
    ("Probe fixes", ("fix_",)),
    ("Coupled two-coil tank", ("pair_",)),
    ("Launch and star node", ("edge_", "star_", "late_", "ready_")),
    ("Coils and supply faults", ("low_q", "air_", "toroid", "drift_", "io_", "tol_")),
    ("Package stress", ("pkg_",)),
    ("Direction reversal", ("dir_",)),
)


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
            rows.append([r["tag"], verdict(r), "—", "—", "—", "—", num(r.get("slips"))])
            continue
        e0, e1 = ref["energy"]["E_bat_fJ"], r["energy"]["E_bat_fJ"]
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
                num(r["slips"]),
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
            "Slips",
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
        s = d.get("stress", {})
        rows.append(
            [
                r["tag"],
                verdict(r),
                num(d.get("gate_events")),
                num(d.get("gate_us"), 3),
                num(d.get("forward")),
                num(d.get("reverse")),
                num(d.get("returned_home")),
                num(d.get("split_mV"), 1),
                num(d.get("s0_ratio"), 3),
                num(s.get("bounce_peak_mV"), 2),
                num(s.get("esd_inject_mA"), 4),
                num(s.get("pad_min_mV"), 1),
            ]
        )
    return table(
        [
            "Run",
            "Result",
            "Gate events",
            "Gate µs",
            "Forward",
            "Reverse",
            "State restored",
            "P1−P3 mV",
            "S0/VDD",
            "Bounce mV",
            "ESD mA",
            "Pad min mV",
        ],
        rows,
    )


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
    (paths.out.parent / "tables.md").write_text("\n\n".join(parts) + "\n")
    (paths.out.parent / "results.json").write_text(json.dumps(clean(results), indent=1))
    closed = [r["energy"]["residual_pct"] for r in results if r.get("energy")]
    print(
        json.dumps(
            {
                "results": len(results),
                "ledgers": len(closed),
                "max_residual_pct": max(closed, default=None),
            }
        )
    )


if __name__ == "__main__":
    main()
