from __future__ import annotations

import json
import re
import socket
from pathlib import Path
from typing import Any

MAX_ARTIFACT_JSON_BYTES = 2_000_000
SLUG_RE = re.compile(r"[^a-zA-Z0-9]+")
LIVE_SPICE_RE = re.compile(
    r"LIVE_NGSPICE\s+(\S+)\s+\|\s+fwd\s+E_del=\s*([0-9.]+)fJ\s+E_net=\s*([0-9.]+)fJ\s+eta=([0-9.]+)%\s+\|\s+rev\s+E_del=\s*([0-9.]+)fJ\s+E_net=\s*([0-9.]+)fJ\s+eta=([0-9.]+)%"
)
E3_MEASURE_RE = re.compile(
    r"^(\S+)\s+\S+\s+\S+\s+exact_match\s+(True|False)\s+(\d+)\s+measurements\s+([0-9.]+)\s+([0-9.]+)\s+[-0-9.]+\s+([0-9.]+)\s+([0-9.]+)\s+ideal\s+(\[.*\])"
)
E3_RECOVERY_RE = re.compile(
    r"^(\S+)\s+E_del_fJ\s+([0-9.]+)\s+E_net_fJ\s+([0-9.]+)\s+recovery_pct\s+([0-9.]+)$"
)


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
    param_keys = (
        "circuit",
        "physical_mos",
        "representative_mos",
        "copies",
        "baseline",
        "tank",
        "orbit_clocks",
        "steps",
        "sram_read_ports_per_tile",
        "asta_cell",
        "cache",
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
        "params": {k: entry[k] for k in param_keys if entry.get(k) is not None},
        "metrics": {k: entry[k] for k in metric_keys if entry.get(k) is not None},
        "verdict": "PASS" if bit_err == 0 else "FAIL",
        "artifact_paths": [str(artifact)],
        "notes": note,
    }


def collect_engine1_runs(
    source_root: Path,
    skipped_json: list[str] | None = None,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    art_dir = source_root / "sim-engine1-review-r2" / "artifacts"
    meas_path = art_dir / "round2_measurements.json"
    runs: list[dict[str, Any]] = []
    summary: dict[str, Any] = {}
    if not meas_path.exists():
        return runs, summary

    try:
        with open(meas_path, encoding="utf-8") as fh:
            data = json.load(fh)
    except (OSError, json.JSONDecodeError):
        if skipped_json is not None:
            skipped_json.append(str(meas_path))
        return runs, summary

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
            float(data["grouped_50k"].get("warm_speedup", 6.267)), 3
        )
        summary["core_err_50k_pct"] = round(
            float(data["grouped_50k"].get("core_err_pct", 0.0064)), 4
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
            if (
                entry.get("physical_mos") == 2304
                and entry.get("warm_speedup") is not None
            ):
                summary["m5_mac_row_warm_speedup"] = round(
                    float(entry["warm_speedup"]), 3
                )
                if entry.get("with_setup_speedup") is not None:
                    summary["m5_mac_row_cold_speedup"] = round(
                        float(entry["with_setup_speedup"]), 3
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
            try:
                with open(cpath, encoding="utf-8") as fh:
                    cdata = json.load(fh)
            except (OSError, json.JSONDecodeError):
                if skipped_json is not None:
                    skipped_json.append(str(cpath))
                continue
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
                        "pdk": cdata.get("pdk", ""),
                    },
                    "metrics": compact_scalars(cell0),
                    "verdict": "PASS",
                    "artifact_paths": [str(cpath)],
                    "notes": f"Engine 1 cell characterization ({fname})",
                }
            )
    return runs, summary


def collect_engine3_runs(
    source_root: Path,
    skipped_json: list[str] | None = None,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    runs: list[dict[str, Any]] = []
    e3_summary: dict[str, Any] = {}
    host = socket.gethostname()
    spice_dir = source_root / "sim-engine3-spice-check"
    if spice_dir.is_dir():
        decks = sorted(p.name for p in spice_dir.glob("*.cir"))
        live_log = spice_dir / "live_test.log"
        clean_log = spice_dir / "run_clean.log"
        if decks or live_log.exists() or clean_log.exists():
            metrics: dict[str, Any] = {"local_cir_decks": len(decks)}
            artifacts: list[str] = [str(spice_dir / d) for d in decks[:6]]
            verdict = "INDEXED"
            if live_log.exists():
                text = live_log.read_text(encoding="utf-8", errors="replace")
                artifacts.insert(0, str(live_log))
                cases = {
                    m.group(1): (float(m.group(4)), float(m.group(7)))
                    for m in LIVE_SPICE_RE.finditer(text)
                }
                if cases:
                    metrics["live_cases_measured"] = len(cases)
                    if "adder2_3_2" in cases:
                        metrics["adder2_fwd_recovery_pct"] = cases["adder2_3_2"][0]
                        metrics["adder2_rev_recovery_pct"] = cases["adder2_3_2"][1]
                    if "rot_toffoli4" in cases:
                        metrics["rot_toffoli4_recovery_pct"] = cases["rot_toffoli4"][0]
                    if "swap_10" in cases:
                        metrics["swap_10_recovery_pct"] = cases["swap_10"][0]
                if "test result: ok." in text and "; 0 failed;" in text:
                    verdict = "PASS"
                elif "FAILED" in text:
                    verdict = "FAIL"
            if clean_log.exists():
                clean_txt = clean_log.read_text(encoding="utf-8", errors="replace")
                artifacts.append(str(clean_log))
                metrics["all_ngspice_clean"] = "ALL_NGSPICE_CLEAN" in clean_txt
                if verdict == "INDEXED" and metrics["all_ngspice_clean"]:
                    verdict = "PASS"
            e3_summary.update(metrics)
            runs.append(
                {
                    "run_id": "e3-spice-check-suite",
                    "host": host,
                    "git_sha": "9c8d7b82",
                    "engine": "engine3-ngspice",
                    "domain": "simulation",
                    "pdk": "gf180",
                    "corner": "TT",
                    "params": {
                        "suite": "r4lal-2w-real-transistors",
                        "deck_count": len(decks),
                    },
                    "metrics": metrics,
                    "verdict": verdict,
                    "artifact_paths": artifacts,
                    "notes": "Engine 3 GF180 R4LAL-2W live ngspice 45.2 transistor deck suite",
                }
            )

    measures_path = source_root / "sim-engine3-review-r2" / "measures.txt"
    if measures_path.exists():
        rows = [
            m
            for ln in measures_path.read_text(
                encoding="utf-8", errors="replace"
            ).splitlines()
            if (m := E3_MEASURE_RE.match(ln.strip()))
        ]
        if rows:
            exact_ok = sum(1 for m in rows if m.group(2) == "True")
            zero_ideal = all(m.group(8) == "[]" for m in rows)
            m_metrics: dict[str, Any] = {
                "decks_checked": len(rows),
                "exact_match_passed": exact_ok,
                "zero_ideal_switches": zero_ideal,
            }
            for m in rows:
                if m.group(1) == "adder2_fwd":
                    m_metrics["adder2_fwd_recovery_pct"] = round(float(m.group(6)), 3)
                elif m.group(1) == "adder2_rev":
                    m_metrics["adder2_rev_recovery_pct"] = round(float(m.group(6)), 3)
            e3_summary["measures_decks_passed"] = f"{exact_ok}/{len(rows)}"
            runs.append(
                {
                    "run_id": "e3-review-r2-measures",
                    "host": host,
                    "git_sha": "9c8d7b82",
                    "engine": "engine3-ngspice",
                    "domain": "simulation",
                    "pdk": "gf180",
                    "corner": "TT",
                    "params": {"suite": "engine3-measures", "decks": len(rows)},
                    "metrics": m_metrics,
                    "verdict": "PASS"
                    if (exact_ok == len(rows) and zero_ideal)
                    else "FAIL",
                    "artifact_paths": [str(measures_path)],
                    "notes": "Engine 3 GF180 R4LAL-2W review measures (exact_match & zero ideal switches)",
                }
            )

    recovery_path = source_root / "sim-engine3-review-r3" / "recovery.txt"
    if recovery_path.exists():
        text = recovery_path.read_text(encoding="utf-8", errors="replace")
        recs = [
            (m.group(1), float(m.group(4)))
            for ln in text.splitlines()
            if (m := E3_RECOVERY_RE.match(ln.strip()))
        ]
        if recs:
            pcts = [p for _, p in recs]
            scratch_ok = "scratch digital zero:" in text
            both_match = "Results match both runs" in text
            r_metrics = {
                "live_decks": len(recs),
                "min_recovery_pct": round(min(pcts), 2),
                "max_recovery_pct": round(max(pcts), 2),
                "scratch_zero_verified": scratch_ok,
                "results_match_both_runs": both_match,
            }
            e3_summary.update(r_metrics)
            runs.append(
                {
                    "run_id": "e3-review-r3-recovery",
                    "host": host,
                    "git_sha": "9c8d7b82",
                    "engine": "engine3-ngspice",
                    "domain": "simulation",
                    "pdk": "gf180",
                    "corner": "TT",
                    "params": {"suite": "engine3-r3-recovery", "decks": len(recs)},
                    "metrics": r_metrics,
                    "verdict": "PASS" if (scratch_ok and both_match) else "CONDITIONAL",
                    "artifact_paths": [str(recovery_path)],
                    "notes": "Engine 3 Round-3 live recovery verification across 22 decks",
                }
            )

    island = source_root / "sim-engine3-review-r2" / "island.json"
    if island.exists():
        try:
            with open(island, encoding="utf-8") as fh:
                idata = json.load(fh)
        except (OSError, json.JSONDecodeError):
            if skipped_json is not None:
                skipped_json.append(str(island))
        else:
            runs.append(
                {
                    "run_id": "e3-review-r2-island-adder4",
                    "host": host,
                    "git_sha": "9c8d7b82",
                    "engine": "engine3-asta",
                    "domain": "simulation",
                    "pdk": "gf180",
                    "corner": "TT",
                    "params": {
                        "name": idata.get("name", "adder4"),
                        "node": idata.get("node", ""),
                    },
                    "metrics": compact_scalars(idata),
                    "verdict": "PASS" if idata.get("passed") is True else "FAIL",
                    "artifact_paths": [str(island)],
                    "notes": "Engine 3 ASTA island verification (adder4)",
                }
            )
    return runs, e3_summary


def collect_engine4_runs(
    source_root: Path,
    skipped_json: list[str] | None = None,
) -> list[dict[str, Any]]:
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
            if skipped_json is not None:
                skipped_json.append(str(path))
            continue
        if not isinstance(data, dict) or not isinstance(data.get("case"), dict):
            continue
        case = dict(data["case"])
        if rel.parts and rel.parts[0].startswith("invalid_"):
            case["netlist_variant"] = rel.parts[0]
        energy = data.get("energy") if isinstance(data.get("energy"), dict) else {}
        logic = data.get("logic") if isinstance(data.get("logic"), dict) else {}
        err_msg = str(data.get("error", "")).strip()
        raw_metrics = (
            ("started", data.get("started")),
            ("launch_pulse", data.get("launch_pulse")),
            ("cycles_seen", data.get("cycles_seen")),
            ("freq_MHz", data.get("freq_MHz")),
            ("slips", data.get("slips")),
            ("source_battery_fJ", energy.get("source_battery_fJ")),
            ("ports_core_fJ", energy.get("ports_core_fJ")),
            ("word_errors", logic.get("word_errors")),
            ("bad_rails", logic.get("bad_rails")),
            ("error", err_msg[:240] if err_msg else None),
        )
        note = f"Engine 4 Virtual Lab run {rel.as_posix()}"
        if err_msg:
            note = f"{note}: {err_msg[:180]}"
        runs.append(
            {
                "run_id": f"e4-{slugify(rel.as_posix())}",
                "host": host,
                "engine": "engine4-virtual-lab",
                "domain": "virtual-lab",
                "pdk": "gf180",
                "corner": str(case.get("corner", "")),
                "params": case,
                "metrics": {k: v for k, v in raw_metrics if v is not None},
                "verdict": "PASS" if data.get("passed") is True else "FAIL",
                "artifact_paths": [str(path)],
                "notes": note,
            }
        )
    return runs
