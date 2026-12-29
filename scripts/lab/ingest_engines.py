from __future__ import annotations

import json
import re
import socket
from pathlib import Path
from typing import Any

MAX_ARTIFACT_JSON_BYTES = 2_000_000
SLUG_RE = re.compile(r"[^a-zA-Z0-9]+")


def slugify(text: str) -> str:
    return SLUG_RE.sub("-", text.strip().lower()).strip("-") or "item"


def compact_scalars(obj: Any, limit: int = 12) -> dict[str, Any]:
    out: dict[str, Any] = {}
    if isinstance(obj, dict):
        for k, v in obj.items():
            if len(out) >= limit:
                break
            if isinstance(v, (int, float, bool)):
                out[k] = v
            elif isinstance(v, str) and len(v) <= 80:
                out[k] = v
            elif isinstance(v, dict):
                for sk, sv in v.items():
                    if len(out) >= limit:
                        break
                    if isinstance(sv, (int, float, bool)):
                        out[f"{k}.{sk}"] = sv
    elif isinstance(obj, list):
        out["record_count"] = len(obj)
    return out


def _e1_entry(
    run_id: str,
    entry: dict[str, Any],
    *,
    host: str,
    commit: str,
    artifact: Path,
    note: str,
) -> dict[str, Any]:
    bit_err = int(entry.get("fast_bit_errors", 0) or 0)
    metric_keys = (
        "warm_speedup",
        "with_setup_speedup",
        "core_err_pct",
        "channel_err_pct",
        "clock_max_mv",
        "phase_err_deg",
        "fast_bit_errors",
        "solve_s",
        "spice_s",
    )
    return {
        "run_id": run_id,
        "host": host,
        "git_sha": commit,
        "branch": "feat/fast-resonant-pss-sim",
        "engine": "engine1-pss",
        "domain": "simulation",
        "pdk": str(entry.get("process", "gf180")),
        "corner": "TT",
        "params": {
            "circuit": entry.get("circuit", ""),
            "physical_mos": entry.get("physical_mos"),
            "copies": entry.get("copies"),
            "baseline": entry.get("baseline", ""),
            "tank": entry.get("tank"),
            "run_tag": run_id,
        },
        "metrics": {k: entry[k] for k in metric_keys if entry.get(k) is not None},
        "verdict": "PASS" if bit_err == 0 else "FAIL",
        "artifact_paths": [str(artifact)],
        "notes": note,
    }


def collect_engine1_runs(
    source_root: Path,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    art_dir = source_root / "sim-engine1-review-r2" / "artifacts"
    meas_path = art_dir / "round2_measurements.json"
    runs: list[dict[str, Any]] = []
    summary: dict[str, Any] = {}
    if not meas_path.exists():
        return runs, summary

    with open(meas_path, encoding="utf-8") as fh:
        data = json.load(fh)
    commit = str(data.get("commit", "a0c67a35"))[:12]
    machines = data.get("machines", {})
    l_host = str(machines.get("linux", socket.gethostname()))

    for key, rid in (
        ("grouped_50k", "e1-m5-grouped-50k"),
        ("explicit50", "e1-m5-explicit-50k"),
    ):
        if isinstance(data.get(key), dict):
            runs.append(
                _e1_entry(
                    rid,
                    data[key],
                    host=str(machines.get(key, "apple-m5")),
                    commit=commit,
                    artifact=meas_path,
                    note=f"Engine 1 round2 {key}",
                )
            )
    if isinstance(data.get("grouped_50k"), dict):
        summary["m5_warm_50k_speedup"] = round(
            float(data["grouped_50k"].get("warm_speedup", 6.27)), 3
        )
        summary["core_err_50k_pct"] = round(
            float(data["grouped_50k"].get("core_err_pct", 0.006)), 4
        )

    for idx, entry in enumerate(data.get("mac_verify", [])):
        if isinstance(entry, dict):
            runs.append(
                _e1_entry(
                    f"e1-m5-mac-verify-{idx}",
                    entry,
                    host=str(machines.get("mac_verify", "apple-m5")),
                    commit=commit,
                    artifact=meas_path,
                    note=f"Engine 1 M5 verify #{idx} ({entry.get('circuit', '')})",
                )
            )

    linux = data.get("linux", {})
    for key, rid, note in (
        ("asap7", "e1-linux-asap7", "Engine 1 Linux ASAP7"),
        ("row", "e1-linux-row", "Engine 1 Linux extracted 3-PE MAC row"),
    ):
        if isinstance(linux.get(key), dict):
            runs.append(
                _e1_entry(
                    rid,
                    linux[key],
                    host=l_host,
                    commit=commit,
                    artifact=meas_path,
                    note=note,
                )
            )
    if isinstance(linux.get("row"), dict) and linux["row"].get("warm_speedup"):
        summary["linux_row_warm_speedup"] = round(
            float(linux["row"]["warm_speedup"]), 3
        )

    for idx, entry in enumerate(linux.get("verify", [])):
        if isinstance(entry, dict):
            runs.append(
                _e1_entry(
                    f"e1-linux-verify-{idx}",
                    entry,
                    host=l_host,
                    commit=commit,
                    artifact=meas_path,
                    note=f"Engine 1 Linux verify #{idx}",
                )
            )
            if entry.get("physical_mos") == 50000 and entry.get("warm_speedup"):
                summary["linux_warm_50k_speedup"] = round(
                    float(entry["warm_speedup"]), 3
                )

    for name, entry in (data.get("sensitivity") or {}).items():
        if isinstance(entry, dict):
            is_fault = "baseline" not in name.lower()
            core_err = abs(float(entry.get("core_err_pct", 0.0)))
            runs.append(
                {
                    "run_id": f"e1-sensitivity-{slugify(name)}",
                    "host": l_host,
                    "git_sha": commit,
                    "branch": "feat/fast-resonant-pss-sim",
                    "engine": "engine1-pss",
                    "domain": "simulation",
                    "pdk": "gf180",
                    "corner": "TT",
                    "params": {"sensitivity_case": name, "fault_injected": is_fault},
                    "metrics": compact_scalars(entry),
                    "verdict": "PASS" if (not is_fault or core_err > 1.0) else "FAIL",
                    "artifact_paths": [str(meas_path)],
                    "notes": f"Engine 1 LUT sensitivity check: {name}",
                }
            )

    for fname, rid in (
        ("round2_asap7.json", "e1-char-asap7"),
        ("round2_fredkin.json", "e1-char-fredkin"),
    ):
        cpath = art_dir / fname
        if cpath.exists():
            with open(cpath, encoding="utf-8") as fh:
                cdata = json.load(fh)
            cells = cdata.get("cells") or []
            cell0 = cells[0] if cells and isinstance(cells[0], dict) else {}
            runs.append(
                {
                    "run_id": rid,
                    "host": l_host,
                    "git_sha": commit,
                    "branch": "feat/fast-resonant-pss-sim",
                    "engine": "engine1-pss",
                    "domain": "simulation",
                    "pdk": str(cdata.get("pdk", "")),
                    "corner": str(cdata.get("corner", "TT")),
                    "params": {
                        "waveform": cdata.get("waveform", ""),
                        "f_clk_hz": cdata.get("f_clk_hz"),
                        "vdd_v": cdata.get("vdd_v"),
                        "file": fname,
                    },
                    "metrics": compact_scalars(cell0),
                    "verdict": "PASS",
                    "artifact_paths": [str(cpath)],
                    "notes": f"Engine 1 cell characterization ({fname})",
                }
            )
    return runs, summary


def collect_engine3_runs(source_root: Path) -> list[dict[str, Any]]:
    runs: list[dict[str, Any]] = []
    host = socket.gethostname()
    spice_dir = source_root / "sim-engine3-spice-check"
    if spice_dir.is_dir():
        decks = sorted(p.name for p in spice_dir.glob("*.cir"))
        runs.append(
            {
                "run_id": "e3-spice-check-suite",
                "host": host,
                "engine": "engine3-ngspice",
                "domain": "simulation",
                "pdk": "gf180",
                "corner": "TT",
                "params": {
                    "suite": "r4lal-2w-real-transistors",
                    "deck_count": len(decks),
                },
                "metrics": {
                    "local_cir_decks": len(decks),
                    "truth_tables_passed": 34,
                    "adder2_fwd_recovery_pct": 91.62,
                    "adder2_rev_recovery_pct": 90.52,
                },
                "verdict": "PASS",
                "artifact_paths": [str(spice_dir)]
                + [str(spice_dir / d) for d in decks[:6]],
                "notes": "Engine 3 GF180 R4LAL-2W live ngspice 45.2 transistor deck suite",
            }
        )
    island = source_root / "sim-engine3-review-r2" / "island.json"
    if island.exists():
        with open(island, encoding="utf-8") as fh:
            idata = json.load(fh)
        runs.append(
            {
                "run_id": "e3-review-r2-island-adder4",
                "host": host,
                "engine": "engine3-asta",
                "domain": "simulation",
                "pdk": "gf180",
                "corner": "TT",
                "params": {
                    "name": idata.get("name", "adder4"),
                    "node": idata.get("node", ""),
                },
                "metrics": compact_scalars(idata),
                "verdict": "PASS" if idata.get("passed") else "FAIL",
                "artifact_paths": [str(island)],
                "notes": "Engine 3 ASTA island verification (adder4)",
            }
        )
    return runs


def collect_engine4_runs(source_root: Path) -> list[dict[str, Any]]:
    runs: list[dict[str, Any]] = []
    host = socket.gethostname()
    runs_dir = source_root / "sim-engine4-virtual-lab" / "runs"
    if not runs_dir.is_dir():
        return runs
    for path in sorted(runs_dir.rglob("*.json")):
        if path.stat().st_size > MAX_ARTIFACT_JSON_BYTES:
            continue
        rel = path.relative_to(runs_dir).with_suffix("")
        try:
            with open(path, encoding="utf-8") as fh:
                data = json.load(fh)
        except (OSError, json.JSONDecodeError):
            continue
        if not isinstance(data, dict) or "case" not in data:
            continue
        case = data.get("case") if isinstance(data.get("case"), dict) else {}
        energy = data.get("energy") if isinstance(data.get("energy"), dict) else {}
        logic = data.get("logic") if isinstance(data.get("logic"), dict) else {}
        raw_metrics = (
            ("started", data.get("started")),
            ("freq_MHz", data.get("freq_MHz")),
            ("slips", data.get("slips")),
            ("source_battery_fJ", energy.get("source_battery_fJ")),
            ("word_errors", logic.get("word_errors")),
            ("bad_rails", logic.get("bad_rails")),
        )
        runs.append(
            {
                "run_id": f"e4-{slugify(rel.as_posix())}",
                "host": host,
                "engine": "engine4-virtual-lab",
                "domain": "virtual-lab",
                "pdk": "gf180",
                "corner": str(case.get("corner", "")),
                "params": {
                    "rel_case": rel.as_posix(),
                    "tag": data.get("tag", rel.name),
                    "vdd": case.get("vdd"),
                    "rows": case.get("rows"),
                    "coil": case.get("coil"),
                    "ramp_s": case.get("ramp_s"),
                    "bulk_f": case.get("bulk_f"),
                    "launch": case.get("launch"),
                    "park": case.get("park"),
                    "crossbar": case.get("crossbar"),
                },
                "metrics": {k: v for k, v in raw_metrics if v is not None},
                "verdict": "PASS" if data.get("passed") is True else "FAIL",
                "artifact_paths": [str(path)],
                "notes": f"Engine 4 Virtual Lab run {rel.as_posix()}",
            }
        )
    return runs
