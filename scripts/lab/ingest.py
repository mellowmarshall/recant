from __future__ import annotations

import json
import socket
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, ingest_engines, program_cards
except ImportError:
    import db
    import ingest_engines
    import program_cards

SKIP_JSON_NAMES = frozenset(
    {
        ".rustc_info.json",
        "fleet-shape.json",
        "playbook.json",
        "round2_env.json",
        "round2_size.json",
        "package.json",
        "tsconfig.json",
    }
)


def _infer_domain(path_text: str) -> str:
    low = path_text.lower()
    if any(k in low for k in ("virtual-lab", "engine4")):
        return "virtual-lab"
    if any(k in low for k in ("magnet", "coil", "htree", "shuttle", "battery-ladder")):
        return "magnetics"
    if any(k in low for k in ("thermal", "3d-cube", "moonshot1")):
        return "thermal"
    if any(k in low for k in ("discovery", "bitnet", "reversible")):
        return "reversible-logic"
    if any(k in low for k in ("gds", "pex", "abutted", "trim", "layout", "floorplan")):
        return "layout"
    return "simulation"


def _infer_pdk(text: str) -> str:
    low = text.lower()
    if "asap7" in low or "7nm" in low:
        return "asap7"
    if "gf180" in low:
        return "gf180"
    return ""


def _infer_report_verdict(head: str) -> str:
    upper = head.upper()
    if "NO-GO" in upper or "FAIL" in upper:
        return "BLOCK"
    if "HOLD" in upper or "ADVISORY" in upper:
        return "CONDITIONAL"
    if "PASS" in upper:
        return "PASS"
    return "CONDITIONAL"


def _artifact_verdict(data: Any) -> str:
    if not isinstance(data, dict):
        return "CONDITIONAL"
    if data.get("passed") is True or data.get("ok") is True:
        return "PASS"
    if data.get("passed") is False or data.get("ok") is False:
        return "FAIL"
    verdict = str(data.get("verdict", "")).upper()
    if verdict in ("PASS", "FAIL", "BLOCK", "RUNAWAY", "CONDITIONAL"):
        return verdict
    return "CONDITIONAL"


def collect_track_and_moonshot_runs(source_root: Path) -> list[dict[str, Any]]:
    runs: list[dict[str, Any]] = []
    host = socket.gethostname()
    entries = sorted(
        list(source_root.glob("track*")) + list(source_root.glob("moonshot*"))
    )
    for entry in entries:
        if entry.is_file() and entry.suffix == ".md":
            head = entry.read_text(encoding="utf-8", errors="replace")[:3000]
            title = next(
                (ln.lstrip("# ").strip() for ln in head.splitlines() if ln.strip()),
                entry.stem,
            )
            runs.append(
                {
                    "run_id": f"report-{ingest_engines.slugify(entry.stem)}",
                    "host": host,
                    "engine": "program-report",
                    "domain": _infer_domain(entry.name),
                    "pdk": _infer_pdk(head),
                    "corner": "",
                    "params": {"report_file": entry.name},
                    "metrics": {"bytes": entry.stat().st_size},
                    "verdict": _infer_report_verdict(head),
                    "artifact_paths": [str(entry)],
                    "notes": title[:200],
                }
            )
            continue
        if not entry.is_dir():
            continue
        domain = _infer_domain(entry.name)
        report = entry / "REPORT.md"
        json_candidates = sorted(
            list(entry.glob("*.json")) + list(entry.glob("*/*.json"))
        )
        valid_jsons = [p for p in json_candidates if p.name not in SKIP_JSON_NAMES]
        if report.exists():
            head = report.read_text(encoding="utf-8", errors="replace")[:3000]
            title = next(
                (ln.lstrip("# ").strip() for ln in head.splitlines() if ln.strip()),
                entry.name,
            )
            runs.append(
                {
                    "run_id": f"report-{ingest_engines.slugify(entry.name)}",
                    "host": host,
                    "engine": "program-report",
                    "domain": domain,
                    "pdk": _infer_pdk(f"{entry.name} {head}"),
                    "corner": "",
                    "params": {"directory": entry.name, "kind": "report"},
                    "metrics": {
                        "json_artifacts": len(valid_jsons),
                        "report_bytes": report.stat().st_size,
                    },
                    "verdict": _infer_report_verdict(head),
                    "artifact_paths": [str(report)],
                    "notes": title[:200],
                }
            )
        for jpath in valid_jsons:
            if jpath.stat().st_size > ingest_engines.MAX_ARTIFACT_JSON_BYTES:
                continue
            try:
                with open(jpath, encoding="utf-8") as fh:
                    jdata = json.load(fh)
            except (OSError, json.JSONDecodeError):
                continue
            rel = jpath.relative_to(entry).with_suffix("").as_posix()
            runs.append(
                {
                    "run_id": (
                        f"artifact-{ingest_engines.slugify(entry.name)}-"
                        f"{ingest_engines.slugify(rel)}"
                    ),
                    "host": host,
                    "engine": "program-artifact",
                    "domain": domain,
                    "pdk": _infer_pdk(f"{entry.name} {rel}"),
                    "corner": str(jdata.get("corner", ""))
                    if isinstance(jdata, dict)
                    else "",
                    "params": {"directory": entry.name, "artifact": rel},
                    "metrics": ingest_engines.compact_scalars(jdata),
                    "verdict": _artifact_verdict(jdata),
                    "artifact_paths": [str(jpath)],
                    "notes": f"Indexed artifact {entry.name}/{rel}.json",
                }
            )
    return runs


def _build_evidence_map(run_ids: set[str]) -> dict[str, list[str]]:
    def present(names: tuple[str, ...]) -> list[str]:
        return [rid for rid in names if rid in run_ids]

    return {
        "WIN-001": present(
            (
                "e1-m5-grouped-50k",
                "e1-linux-verify-4",
                "e1-linux-row",
                "e1-m5-mac-verify-5",
                "e1-char-asap7",
                "e1-char-fredkin",
            )
        ),
        "WIN-002": present(("e3-spice-check-suite", "e3-review-r2-island-adder4")),
        "WIN-003": present(
            ("report-moonshot2-gf180-shuttle-top", "report-track8-algo-magnetics-dir")
        ),
        "WIN-004": present(
            (
                "e4-base-ss",
                "e4-cal-dir-ss",
                "e4-cal-dir-tt",
                "e4-cal-dir-ff",
                "e4-bulk1uf-edge-100ns-tt",
                "e4-bulk1uf-edge-300ns-tt",
            )
        ),
        "DEAD-003": present(("report-moonshot1-7nm-3d-cube",)),
        "DEAD-007": present(
            (
                "e4-bulk1uf-edge-1000ns-tt",
                "e4-first47nf-edge-1000ns-tt",
                "e4-bulk1uf-edge-long-tt",
            )
        ),
        "DEAD-008": present(("report-moonshot2-gf180-shuttle-top",)),
        "HYP-001": [
            rid
            for rid in sorted(run_ids)
            if rid.startswith("artifact-track1-reversible-discovery-")
        ][:3],
    }


def ingest_program(
    data_root: Path,
    *,
    source_root: Path | None = None,
    include_cards: bool = True,
) -> dict[str, Any]:
    src = source_root or data_root
    db.init_store(data_root)
    e1_runs, e1_metrics = ingest_engines.collect_engine1_runs(src)
    e3_runs = ingest_engines.collect_engine3_runs(src)
    e4_runs = ingest_engines.collect_engine4_runs(src)
    tm_runs = collect_track_and_moonshot_runs(src)
    all_runs = e1_runs + e3_runs + e4_runs + tm_runs

    runs_changed = sum(1 for r in all_runs if db.log_run(data_root, r)["changed"])
    evidence_map = _build_evidence_map({r["run_id"] for r in all_runs})

    cards_changed = 0
    edges_changed = 0
    total_cards = 0
    total_edges = 0
    if include_cards:
        cards, edges = program_cards.build_program_cards(
            evidence_map, e1_metrics or None
        )
        total_cards = len(cards)
        total_edges = len(edges)
        cards_changed = sum(1 for c in cards if db.log_card(data_root, c)["changed"])
        edges_changed = sum(
            1 for e in edges if db.link_records(data_root, e)["changed"]
        )

    return {
        "source_root": str(src),
        "data_root": str(data_root),
        "runs_scanned": len(all_runs),
        "runs_changed": runs_changed,
        "engine1_runs": len(e1_runs),
        "engine3_runs": len(e3_runs),
        "engine4_runs": len(e4_runs),
        "track_moonshot_runs": len(tm_runs),
        "cards_total": total_cards,
        "cards_changed": cards_changed,
        "edges_total": total_edges,
        "edges_changed": edges_changed,
    }
