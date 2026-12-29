from __future__ import annotations

import json
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, schema
except ImportError:
    import db
    import schema


def check_retry(
    root: Path,
    *,
    domain: str = "",
    params: Any = None,
    tags: list[str] | None = None,
    text: str = "",
    exclude_run_id: str = "",
) -> dict[str, Any]:
    db_path = schema.paths_for_root(root)[0]
    if not db_path.exists():
        return {
            "blocked": False,
            "params_hash": "",
            "failed_runs": [],
            "dead_cards": [],
        }
    params_obj = schema.parse_json_field(params, {}, "params")
    p_hash = schema.compute_params_hash(params_obj) if params_obj else ""
    req_tags = {t.strip().lower() for t in (tags or []) if t.strip()}
    query_tokens = schema.extract_tokens(params_obj) | schema.extract_tokens(text)
    query_tokens |= req_tags

    failed_runs: list[dict[str, Any]] = []
    dead_cards: list[dict[str, Any]] = []
    fail_placeholders = ", ".join("?" for _ in schema.FAILED_VERDICTS)
    fail_values = tuple(sorted(schema.FAILED_VERDICTS))

    with db.connect(db_path) as conn:
        if p_hash:
            rows = conn.execute(
                f"SELECT run_id, verdict, domain, created_at, notes FROM runs "
                f"WHERE params_hash = ? AND verdict IN ({fail_placeholders}) "
                f"ORDER BY created_at DESC",
                (p_hash, *fail_values),
            ).fetchall()
            for r in rows:
                if exclude_run_id and r["run_id"] == exclude_run_id:
                    continue
                failed_runs.append(dict(r))

        failed_ids = {r["run_id"] for r in failed_runs}
        card_rows = conn.execute(
            "SELECT * FROM cards WHERE kind = 'DEAD' ORDER BY card_id"
        ).fetchall()
        for c in card_rows:
            reasons = _match_dead_card(
                c,
                domain=domain,
                has_filters=bool(params_obj or req_tags or text.strip()),
                req_tags=req_tags,
                query_tokens=query_tokens,
                failed_ids=failed_ids,
            )
            if reasons:
                dead_cards.append(
                    {
                        "card_id": c["card_id"],
                        "domain": c["domain"],
                        "title": c["title"],
                        "root_cause": c["root_cause"],
                        "reopen_condition": c["reopen_condition"],
                        "evidence_ids": sorted(json.loads(c["evidence_ids_json"])),
                        "matched_on": list(dict.fromkeys(reasons)),
                    }
                )
    return {
        "blocked": bool(failed_runs or dead_cards),
        "params_hash": p_hash,
        "failed_runs": failed_runs,
        "dead_cards": dead_cards,
    }


def _match_dead_card(
    card_row: Any,
    *,
    domain: str,
    has_filters: bool,
    req_tags: set[str],
    query_tokens: set[str],
    failed_ids: set[str],
) -> list[str]:
    reasons: list[str] = []
    c_tags = {t.lower() for t in json.loads(card_row["tags_json"])}
    c_evidence = set(json.loads(card_row["evidence_ids_json"]))
    for rid in sorted(failed_ids & c_evidence):
        reasons.append(f"evidence_run:{rid}")
    for tag in sorted(req_tags & c_tags):
        reasons.append(f"tag:{tag}")
    same_domain = bool(domain) and card_row["domain"].lower() == domain.lower()
    if same_domain:
        if not has_filters:
            reasons.append(f"domain:{domain}")
        else:
            tag_hits = sorted((query_tokens - req_tags) & c_tags)
            if tag_hits:
                reasons.extend(f"domain+tag:{t}" for t in tag_hits)
            elif not reasons:
                card_tokens = schema.extract_tokens(
                    f"{card_row['title']} {card_row['root_cause']}"
                )
                kw_hits = sorted(query_tokens & card_tokens)
                if len(kw_hits) >= 2:
                    reasons.extend(f"keyword:{k}" for k in kw_hits[:4])
    elif query_tokens and not domain:
        for tag in sorted(query_tokens & c_tags):
            reasons.append(f"tag:{tag}")
    return reasons
