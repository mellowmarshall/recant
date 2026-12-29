from __future__ import annotations

import json
import re
import socket
from pathlib import Path
from typing import Any

try:
    from scripts.lab import (
        db,
        ingest_engine3,
        ingest_engines,
        program_cards,
        schema,
        store_sync,
    )
except ImportError:
    import db
    import ingest_engine3
    import ingest_engines
    import program_cards
    import schema
    import store_sync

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
VERDICT_LINE_RE = re.compile(
    r"^(?:verdict|conclusion|status|decision)\s*:\s*(.+)$", re.IGNORECASE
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


def _clean_md_line(line: str) -> str:
    return re.sub(r"[*_`]+", "", line).strip()


def infer_report_verdict(text: str) -> str:
    lines = [_clean_md_line(ln) for ln in text.splitlines()[:45]]
    has_pass = False
    has_block = False
    has_conditional = False
    for raw in lines:
        if not raw or raw.startswith("#") or raw.startswith("|") or raw == "---":
            continue
        m = VERDICT_LINE_RE.match(raw)
        target = m.group(1).strip() if m else raw
        low = target.lower()
        if re.search(r"(?:^|\.\s+)no-go\b", low) or re.match(r"^block(?:ed)?\b", low):
            has_block = True
        if (
            re.search(r"(?:^|\.\s+)hold\b", low)
            or "advisory" in low
            or "do not freeze" in low
            or "do not claim" in low
            or "not viable" in low
        ):
            has_conditional = True
        if (
            re.match(r"^(?:pass|go)\b", low)
            or "passes official foundry drc" in low
            or "pass official drc" in low
        ):
            has_pass = True
    if has_block and not has_pass:
        return "BLOCK"
    if has_conditional or (has_block and has_pass):
        return "CONDITIONAL"
    if has_pass:
        return "PASS"
    return "INDEXED"


def _scan_nested_verdict(obj: Any, depth: int = 0) -> tuple[bool, bool]:
    if depth > 4:
        return False, False
    saw_fail = False
    saw_pass = False
    if isinstance(obj, dict):
        for k in ("passed", "ok", "arith_ok", "all_passed", "verified"):
            if k in obj and isinstance(obj[k], bool):
                if obj[k] is False:
                    saw_fail = True
                else:
                    saw_pass = True
        err = obj.get("error")
        if isinstance(err, str) and err.strip():
            saw_fail = True
        for v in obj.values():
            if isinstance(v, (dict, list)):
                nf, np = _scan_nested_verdict(v, depth + 1)
                saw_fail = saw_fail or nf
                saw_pass = saw_pass or np
    elif isinstance(obj, list):
        for item in obj[:200]:
            if isinstance(item, (dict, list)):
                nf, np = _scan_nested_verdict(item, depth + 1)
                saw_fail = saw_fail or nf
                saw_pass = saw_pass or np
    return saw_fail, saw_pass


def infer_artifact_verdict(data: Any) -> str:
    if not isinstance(data, dict):
        return "INDEXED"
    for key in ("verdict", "status"):
        val = data.get(key)
        if isinstance(val, str):
            up = val.strip().upper()
            if up in ("PASS", "OK", "GO", "VERIFIED"):
                saw_fail, _ = _scan_nested_verdict(data)
                return "FAIL" if saw_fail else "PASS"
            if up in ("FAIL", "FAILED", "ERROR"):
                return "FAIL"
            if up in ("BLOCK", "BLOCKED", "NO-GO", "NOGO"):
                return "BLOCK"
            if up == "RUNAWAY":
                return "RUNAWAY"
            if up in ("CONDITIONAL", "HOLD", "ADVISORY"):
                return "CONDITIONAL"
    saw_fail, saw_pass = _scan_nested_verdict(data)
    if saw_fail:
        return "FAIL"
    if saw_pass:
        return "PASS"
    return "INDEXED"


def collect_track_and_moonshot_runs(
    source_root: Path,
    skipped_json: list[str] | None = None,
) -> list[dict[str, Any]]:
    runs: list[dict[str, Any]] = []
    host = socket.gethostname()
    entries = sorted(
        list(source_root.glob("track*")) + list(source_root.glob("moonshot*"))
    )
    for entry in entries:
        if entry.is_file() and entry.suffix == ".md":
            head = entry.read_text(encoding="utf-8", errors="replace")[:4000]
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
                    "params": {"report_name": entry.stem},
                    "metrics": {"bytes": entry.stat().st_size},
                    "verdict": infer_report_verdict(head),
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
            head = report.read_text(encoding="utf-8", errors="replace")[:4000]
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
                    "verdict": infer_report_verdict(head),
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
                if skipped_json is not None:
                    skipped_json.append(str(jpath))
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
                    "verdict": infer_artifact_verdict(jdata),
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
        "ENGINE-3": present(
            (
                "e3-review-r2-measures",
                "e3-review-r3-recovery",
                "e3-spice-check-suite",
                "e3-review-r2-island-adder4",
            )
        ),
        "HYP-003": present(
            ("report-moonshot2-gf180-shuttle-top", "report-track8-algo-magnetics-dir")
        ),
        "HYP-004": present(
            (
                "e4-cal-std-ss",
                "e4-cal-dir-ss",
                "e4-cal-dir-tt",
                "e4-cal-dir-ff",
                "e4-bulk1uf-edge-100ns-tt",
                "e4-bulk1uf-edge-300ns-tt",
                "e4-dir-ss",
            )
        ),
        "HYP-005": present(("artifact-track1-reversible-discovery-routeb-oracle",)),
        "DEAD-003": present(("report-moonshot1-7nm-3d-cube",)),
        "DEAD-007": present(
            (
                "e4-bulk1uf-edge-1000ns-tt",
                "e4-first47nf-edge-1000ns-tt",
                "e4-edge-1000ns-tt",
                "e4-bulk1uf-edge-long-tt",
            )
        ),
        "DEAD-008": present(("report-moonshot2-gf180-shuttle-top",)),
    }


def _prevalidate_batch(
    conn: Any,
    runs: list[dict[str, Any]],
    cards: list[dict[str, Any]],
    edges: list[dict[str, Any]],
    *,
    preserve: bool,
) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]]]:
    norm_runs = [schema.normalize_run(r) for r in runs]
    norm_cards = [schema.normalize_card(c) for c in cards]
    norm_edges = [schema.normalize_edge(e) for e in edges]
    if not preserve:
        for rec in norm_runs:
            existing = conn.execute(
                "SELECT * FROM runs WHERE run_id = ?", (rec["run_id"],)
            ).fetchone()
            db.check_run_guard(existing, rec, force=False, reopen_reason="")
        for rec in norm_cards:
            existing = conn.execute(
                "SELECT * FROM cards WHERE card_id = ?", (rec["card_id"],)
            ).fetchone()
            db.check_card_guard(existing, rec, force=False, reopen_reason="")
    return norm_runs, norm_cards, norm_edges


def ingest_program(
    data_root: Path,
    *,
    source_root: Path | None = None,
    include_cards: bool = True,
    overwrite_manual: bool = False,
) -> dict[str, Any]:
    src = source_root or data_root
    skipped_json: list[str] = []
    e1_runs, e1_metrics = ingest_engines.collect_engine1_runs(src, skipped_json)
    e3_runs, e3_metrics = ingest_engine3.collect_engine3_runs(src, skipped_json)
    e4_runs = ingest_engines.collect_engine4_runs(src, skipped_json)
    tm_runs = collect_track_and_moonshot_runs(src, skipped_json)
    all_runs = e1_runs + e3_runs + e4_runs + tm_runs

    evidence_map = _build_evidence_map({r["run_id"] for r in all_runs})
    cards: list[dict[str, Any]] = []
    edges: list[dict[str, Any]] = []
    if include_cards:
        cards, edges = program_cards.build_program_cards(
            evidence_map, {"e1": e1_metrics, "e3": e3_metrics}
        )

    preserve = not overwrite_manual
    runs_changed = runs_preserved = 0
    cards_changed = cards_preserved = 0
    edges_changed = edges_preserved = 0

    with db.store_lock(data_root):
        db_path = store_sync.ensure_ready_for_write_locked(data_root)
        with db.connect(db_path) as conn:
            _prevalidate_batch(conn, all_runs, cards, edges, preserve=preserve)
            for r in all_runs:
                res = db.log_run_locked(data_root, conn, r, preserve_existing=preserve)
                runs_changed += int(res["changed"])
                runs_preserved += int(res.get("preserved", False))
            for c in cards:
                res = db.log_card_locked(data_root, conn, c, preserve_existing=preserve)
                cards_changed += int(res["changed"])
                cards_preserved += int(res.get("preserved", False))
            for e in edges:
                res = db.link_records_locked(
                    data_root, conn, e, preserve_existing=preserve
                )
                edges_changed += int(res["changed"])
                edges_preserved += int(res.get("preserved", False))
            conn.commit()

    return {
        "source_root": str(src),
        "data_root": str(data_root),
        "runs_scanned": len(all_runs),
        "runs_changed": runs_changed,
        "runs_preserved": runs_preserved,
        "engine1_runs": len(e1_runs),
        "engine3_runs": len(e3_runs),
        "engine4_runs": len(e4_runs),
        "track_moonshot_runs": len(tm_runs),
        "cards_total": len(cards),
        "cards_changed": cards_changed,
        "cards_preserved": cards_preserved,
        "edges_total": len(edges),
        "edges_changed": edges_changed,
        "edges_preserved": edges_preserved,
        "skipped_unparseable_json": len(skipped_json),
        "skipped_json_paths": skipped_json,
    }
