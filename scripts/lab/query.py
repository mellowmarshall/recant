from __future__ import annotations

import json
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, schema, store_sync
except ImportError:
    import db
    import schema
    import store_sync


def _row_to_card(row: Any) -> dict[str, Any]:
    return {
        "card_id": row["card_id"],
        "kind": row["kind"],
        "domain": row["domain"],
        "tags": json.loads(row["tags_json"]),
        "title": row["title"],
        "summary": row["summary"],
        "measured": json.loads(row["measured_json"]),
        "root_cause": row["root_cause"],
        "reopen_condition": row["reopen_condition"],
        "evidence_ids": json.loads(row["evidence_ids_json"]),
        "consensus": row["consensus"],
        "validity_bounds": row["validity_bounds"],
        "thread_link": row["thread_link"],
        "updated_at": row["updated_at"],
    }


def _row_to_run(row: Any) -> dict[str, Any]:
    return {
        "run_id": row["run_id"],
        "created_at": row["created_at"],
        "host": row["host"],
        "git_sha": row["git_sha"],
        "branch": row["branch"],
        "engine": row["engine"],
        "domain": row["domain"],
        "pdk": row["pdk"],
        "corner": row["corner"],
        "params_hash": row["params_hash"],
        "params": json.loads(row["params_json"]),
        "metrics": json.loads(row["metrics_json"]),
        "verdict": row["verdict"],
        "artifact_paths": json.loads(row["artifact_paths_json"]),
        "thread_link": row["thread_link"],
        "notes": row["notes"],
    }


def _card_matches(
    card: dict[str, Any],
    *,
    domain: str | None,
    tag: str | None,
    kind: str | None,
    text: str | None,
) -> bool:
    if domain and card["domain"].lower() != domain.lower():
        return False
    if kind and card["kind"].upper() != kind.upper():
        return False
    if tag and tag.lower() not in [t.lower() for t in card["tags"]]:
        return False
    if text:
        needle = text.lower()
        hay = " ".join(
            [
                card["card_id"],
                card["title"],
                card["summary"],
                card["root_cause"],
                card["reopen_condition"],
                " ".join(card["tags"]),
                schema.canonical_json(card["measured"]),
            ]
        ).lower()
        if needle not in hay:
            return False
    return True


def _run_matches(
    run: dict[str, Any],
    *,
    domain: str | None,
    tag: str | None,
    verdict: str | None,
    text: str | None,
) -> bool:
    if domain and run["domain"].lower() != domain.lower():
        return False
    if verdict and run["verdict"].upper() != verdict.upper():
        return False
    if tag:
        needle = tag.lower()
        hay = " ".join(
            [
                run["run_id"],
                run["engine"],
                run["pdk"],
                run["corner"],
                run["notes"],
                schema.canonical_json(run["params"]),
            ]
        ).lower()
        if needle not in hay:
            return False
    if text:
        needle = text.lower()
        hay = " ".join(
            [
                run["run_id"],
                run["engine"],
                run["domain"],
                run["pdk"],
                run["corner"],
                run["notes"],
                schema.canonical_json(run["params"]),
                schema.canonical_json(run["metrics"]),
            ]
        ).lower()
        if needle not in hay:
            return False
    return True


def query_store(
    root: Path,
    *,
    domain: str | None = None,
    tag: str | None = None,
    kind: str | None = None,
    verdict: str | None = None,
    text: str | None = None,
    limit: int = 25,
) -> dict[str, Any]:
    db_path = store_sync.prepare_read(root)
    with db.store_lock(root, shared=True):
        with db.connect(db_path) as conn:
            card_rows = conn.execute(
                "SELECT * FROM cards "
                "ORDER BY CASE kind WHEN 'DEAD' THEN 0 WHEN 'WIN' THEN 1 ELSE 2 END, card_id"
            ).fetchall()
            run_rows = conn.execute(
                "SELECT * FROM runs "
                "ORDER BY CASE WHEN engine = 'program-artifact' THEN 1 ELSE 0 END, "
                "created_at DESC, run_id"
            ).fetchall()
            edge_rows = conn.execute(
                "SELECT * FROM edges ORDER BY src_id, relation, dst_id"
            ).fetchall()

    cards = [
        c
        for c in (_row_to_card(r) for r in card_rows)
        if _card_matches(c, domain=domain, tag=tag, kind=kind, text=text)
    ]
    all_runs = [
        r
        for r in (_row_to_run(row) for row in run_rows)
        if _run_matches(r, domain=domain, tag=tag, verdict=verdict, text=text)
    ]
    if kind and not verdict:
        linked_ids = {eid for c in cards for eid in c["evidence_ids"]}
        runs = [r for r in all_runs if r["run_id"] in linked_ids]
    else:
        runs = all_runs

    shown_runs = runs[:limit] if limit > 0 else runs
    keep_ids = {c["card_id"] for c in cards} | {r["run_id"] for r in shown_runs}
    edges = [
        dict(e) for e in edge_rows if e["src_id"] in keep_ids or e["dst_id"] in keep_ids
    ]
    return {
        "counts": {
            "cards": len(cards),
            "runs": len(runs),
            "shown_runs": len(shown_runs),
            "edges": len(edges),
            "win": sum(1 for c in cards if c["kind"] == "WIN"),
            "dead": sum(1 for c in cards if c["kind"] == "DEAD"),
            "hyp": sum(1 for c in cards if c["kind"] == "HYP"),
        },
        "cards": cards,
        "runs": shown_runs,
        "edges": edges,
    }


def _compact_metrics(metrics: dict[str, Any], max_items: int = 4) -> str:
    parts: list[str] = []
    for k, v in list(metrics.items())[:max_items]:
        if isinstance(v, float):
            parts.append(f"{k}={v:.4g}")
        elif isinstance(v, (int, str, bool)):
            parts.append(f"{k}={v}")
    return ", ".join(parts)


def format_brief(result: dict[str, Any], filters: dict[str, Any] | None = None) -> str:
    counts = result["counts"]
    cards = result["cards"]
    runs = result["runs"]
    active = [f"{k}={v}" for k, v in (filters or {}).items() if v]
    scope = ", ".join(active) if active else "all domains"
    lines = [
        f"RECANT-LAB PRE-FLIGHT BRIEF ({scope})",
        (
            f"Summary: {counts.get('dead', 0)} DEAD, {counts.get('win', 0)} WIN, "
            f"{counts.get('hyp', 0)} HYP, {counts.get('runs', 0)} runs matched "
            f"({counts.get('shown_runs', len(runs))} shown)."
        ),
    ]
    dead = [c for c in cards if c["kind"] == "DEAD"]
    wins = [c for c in cards if c["kind"] == "WIN"]
    hyps = [c for c in cards if c["kind"] == "HYP"]

    if dead:
        lines.append("")
        lines.append("DO NOT RETRY (DEAD):")
        for c in dead:
            lines.append(f"- {c['card_id']} [{c['domain']}]: {c['title']}.")
            if c["root_cause"]:
                lines.append(f"  Cause: {c['root_cause']}")
            lines.append(f"  Reopen only if: {c['reopen_condition']}")

    if wins:
        lines.append("")
        lines.append("VERIFIED BASELINES (WIN):")
        for c in wins:
            lines.append(f"- {c['card_id']} [{c['domain']}]: {c['title']}.")
            lines.append(f"  Result: {c['summary']}")
            if c["consensus"]:
                lines.append(f"  Consensus: {c['consensus']}")

    if hyps:
        lines.append("")
        lines.append("ACTIVE HYPOTHESES (HYP):")
        for c in hyps:
            lines.append(
                f"- {c['card_id']} [{c['domain']}]: {c['title']}. {c['summary']}"
            )

    if runs:
        lines.append("")
        lines.append(
            f"MATCHED RUNS (top {len(runs)} of {counts.get('runs', len(runs))}):"
        )
        for r in runs:
            m_str = _compact_metrics(r["metrics"])
            pdk_corner = "/".join(x for x in (r["pdk"], r["corner"]) if x) or "-"
            tail = f" | {m_str}" if m_str else ""
            lines.append(
                f"- {r['run_id']} [{r['verdict']}] {r['engine'] or r['domain']} ({pdk_corner}){tail}"
            )
    return "\n".join(lines)


def format_retry_brief(check: dict[str, Any], domain: str) -> str:
    if not check["blocked"]:
        return (
            f"CHECK-RETRY CLEAR (domain={domain or 'any'}, params_hash={check['params_hash'] or 'none'}).\n"
            "No failed run or DEAD card matches this request."
        )
    lines = [
        f"CHECK-RETRY BLOCKED (domain={domain or 'any'}, params_hash={check['params_hash'] or 'none'})."
    ]
    for r in check["failed_runs"]:
        lines.append(
            f"- Prior failed run: {r['run_id']} [{r['verdict']}] ({r['domain']}) — {r['notes'] or 'no notes'}"
        )
    for c in check["dead_cards"]:
        reasons = ", ".join(c["matched_on"])
        lines.append(
            f"- Active DEAD card: {c['card_id']} [{c['domain']}] {c['title']} (matched: {reasons})."
        )
        lines.append(f"  Reopen only if: {c['reopen_condition']}")
    return "\n".join(lines)
