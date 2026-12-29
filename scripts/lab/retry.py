from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, schema
except ImportError:
    import db
    import schema


def _lookup_field(params: dict[str, Any], aliases: list[str]) -> tuple[bool, Any]:
    for alias in aliases:
        key = alias.strip().lower()
        if key in params:
            return True, params[key]
    return False, None


def _is_number(val: Any) -> bool:
    return isinstance(val, (int, float)) and not isinstance(val, bool)


def _cond_holds(params: dict[str, Any], cond: dict[str, Any]) -> bool:
    fields = cond.get("field")
    aliases = [fields] if isinstance(fields, str) else list(fields or [])
    found, val = _lookup_field(params, aliases)
    if not found:
        return False
    if "eq" in cond:
        target = cond["eq"]
        if isinstance(target, bool):
            return isinstance(val, bool) and val is target
        if isinstance(target, str):
            return isinstance(val, str) and val.strip().lower() == target.lower()
        if _is_number(target):
            return _is_number(val) and float(val) == float(target)
        return val == target
    if "contains" in cond:
        if not isinstance(val, str):
            return False
        norm_val = re.sub(r"[^a-z0-9]+", "", val.lower())
        norm_pat = re.sub(r"[^a-z0-9]+", "", str(cond["contains"]).lower())
        return bool(norm_pat) and norm_pat in norm_val
    if "gte" in cond:
        return _is_number(val) and float(val) >= float(cond["gte"])
    if "lte" in cond:
        return _is_number(val) and float(val) <= float(cond["lte"])
    if "gt" in cond:
        return _is_number(val) and float(val) > float(cond["gt"])
    if "lt" in cond:
        return _is_number(val) and float(val) < float(cond["lt"])
    return False


def _match_rules(params: dict[str, Any], measured: dict[str, Any]) -> list[str]:
    if not params:
        return []
    rules = measured.get("match_rules")
    if not isinstance(rules, list):
        return []
    hits: list[str] = []
    for idx, rule in enumerate(rules):
        if not isinstance(rule, dict):
            continue
        conds = rule.get("all")
        if (
            isinstance(conds, list)
            and conds
            and all(_cond_holds(params, c) for c in conds)
        ):
            label = str(rule.get("name", f"rule_{idx}"))
            hits.append(f"rule:{label}")
    return hits


def _match_dead_card(
    card_row: Any,
    *,
    domain: str,
    clean_params: dict[str, Any],
    specific_req_tags: set[str],
    failed_ids: set[str],
) -> list[str]:
    reasons: list[str] = []
    c_evidence = set(json.loads(card_row["evidence_ids_json"]))
    for rid in sorted(failed_ids & c_evidence):
        reasons.append(f"evidence_run:{rid}")

    domain_ok = (not domain) or (card_row["domain"].lower() == domain.lower())
    if not domain_ok:
        return reasons

    measured = json.loads(card_row["measured_json"])
    if isinstance(measured, dict):
        reasons.extend(_match_rules(clean_params, measured))

    c_tags = {
        t.lower() for t in json.loads(card_row["tags_json"])
    } - schema.GENERIC_STOP_TAGS
    tag_hits = sorted(specific_req_tags & c_tags)
    if len(tag_hits) >= 2:
        reasons.extend(f"tags:{'+'.join(tag_hits[:4])}" for _ in (0,))
    return list(dict.fromkeys(reasons))


def check_retry(
    root: Path,
    *,
    domain: str = "",
    params: Any = None,
    tags: list[str] | None = None,
    exclude_run_id: str = "",
) -> dict[str, Any]:
    with db.store_lock(root, shared=True):
        db_path = db.require_initialized_db(root)
        raw_params = schema.parse_json_field(params, {}, "params")
        clean_params = schema.canonicalize_params(raw_params) if raw_params else {}
        if not isinstance(clean_params, dict):
            clean_params = {}
        p_hash = schema.compute_params_hash(clean_params) if clean_params else ""
        specific_req_tags = {
            t.strip().lower() for t in (tags or []) if t.strip()
        } - schema.GENERIC_STOP_TAGS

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
                    clean_params=clean_params,
                    specific_req_tags=specific_req_tags,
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
                            "matched_on": reasons,
                        }
                    )
    return {
        "blocked": bool(failed_runs or dead_cards),
        "params_hash": p_hash,
        "failed_runs": failed_runs,
        "dead_cards": dead_cards,
    }
