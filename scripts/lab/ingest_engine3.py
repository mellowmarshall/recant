from __future__ import annotations

import json
import re
import socket
from pathlib import Path
from typing import Any

try:
    from scripts.lab import ingest_engines
except ImportError:
    import ingest_engines

LIVE_SPICE_RE = re.compile(
    r"LIVE_NGSPICE\s+(\S+)\s+\|\s+fwd\s+E_del=\s*([0-9.]+)fJ\s+E_net=\s*([0-9.]+)fJ\s+eta=([0-9.]+)%\s+\|\s+rev\s+E_del=\s*([0-9.]+)fJ\s+E_net=\s*([0-9.]+)fJ\s+eta=([0-9.]+)%"
)
E3_MEASURE_RE = re.compile(
    r"^(\S+)\s+\S+\s+\S+\s+exact_match\s+(True|False)\s+(\d+)\s+measurements\s+([0-9.]+)\s+([0-9.]+)\s+[-0-9.]+\s+([0-9.]+)\s+([0-9.]+)\s+ideal\s+(\[.*\])"
)
E3_RECOVERY_RE = re.compile(
    r"^(\S+)\s+E_del_fJ\s+([0-9.]+)\s+E_net_fJ\s+([0-9.]+)\s+recovery_pct\s+([0-9.]+)$"
)


def _read_e3_remote_meta(source_root: Path) -> tuple[str, str]:
    for fname in ("remote-final.log", "remote.log"):
        path = source_root / "sim-engine3-review-r3" / fname
        if path.exists():
            lines = [
                ln.strip()
                for ln in path.read_text(
                    encoding="utf-8", errors="replace"
                ).splitlines()
                if ln.strip()
            ]
            sha = (
                lines[0][:12]
                if lines and re.fullmatch(r"[0-9a-fA-F]{7,40}", lines[0])
                else ""
            )
            branch = lines[1] if len(lines) >= 2 else ""
            if sha:
                return sha, branch
    return "", ""


def collect_engine3_runs(
    source_root: Path,
    skipped_json: list[str] | None = None,
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    runs: list[dict[str, Any]] = []
    e3_summary: dict[str, Any] = {}
    host = socket.gethostname()
    e3_sha, e3_branch = _read_e3_remote_meta(source_root)
    if e3_sha:
        e3_summary["commit"] = e3_sha
    if e3_branch:
        e3_summary["branch"] = e3_branch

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
                    "git_sha": e3_sha,
                    "branch": e3_branch,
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
            e3_summary["zero_ideal_switches"] = zero_ideal
            runs.append(
                {
                    "run_id": "e3-review-r2-measures",
                    "host": host,
                    "git_sha": e3_sha,
                    "branch": e3_branch,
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
                    "git_sha": e3_sha,
                    "branch": e3_branch,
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
                    "git_sha": e3_sha,
                    "branch": e3_branch,
                    "engine": "engine3-asta",
                    "domain": "simulation",
                    "pdk": "gf180",
                    "corner": "TT",
                    "params": {
                        "name": idata.get("name", "adder4"),
                        "node": idata.get("node", ""),
                    },
                    "metrics": ingest_engines.compact_scalars(idata),
                    "verdict": "PASS" if idata.get("passed") is True else "FAIL",
                    "artifact_paths": [str(island)],
                    "notes": "Engine 3 ASTA island verification (adder4)",
                }
            )
    return runs, e3_summary
