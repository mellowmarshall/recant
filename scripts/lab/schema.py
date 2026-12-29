from __future__ import annotations

import hashlib
import json
import re
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

DEFAULT_DATA_ROOT = Path("/data/Dev/recant")
VALID_VERDICTS = frozenset({"PASS", "FAIL", "BLOCK", "RUNAWAY", "CONDITIONAL"})
FAILED_VERDICTS = frozenset({"FAIL", "BLOCK", "RUNAWAY"})
VALID_CARD_KINDS = frozenset({"WIN", "DEAD", "HYP"})
VALID_RELATIONS = frozenset(
    {"VERIFIED_BY", "REFUTED_BY", "FEEDS_INTO", "SUPERSEDES", "DUPLICATES"}
)
TOKEN_RE = re.compile(r"[a-z0-9][a-z0-9._+-]{1,}")
STOP_TOKENS = frozenset(
    {
        "the",
        "and",
        "for",
        "with",
        "from",
        "only",
        "not",
        "per",
        "all",
        "true",
        "false",
        "none",
        "null",
        "run",
        "test",
        "pass",
        "fail",
        "gf180",
        "asap7",
    }
)


def paths_for_root(root: Path) -> tuple[Path, Path, Path, Path, Path]:
    return (
        root / "lab.db",
        root / "lab_runs.jsonl",
        root / "lab_cards.jsonl",
        root / "lab_edges.jsonl",
        root / "cards",
    )


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def canonical_json(obj: Any) -> str:
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=True)


def compute_params_hash(params: Any) -> str:
    return hashlib.sha256(canonical_json(params).encode("utf-8")).hexdigest()


def parse_json_field(value: Any, default: Any, field_name: str) -> Any:
    if value is None or value == "":
        return default
    if isinstance(value, str):
        try:
            return json.loads(value)
        except json.JSONDecodeError as exc:
            raise ValueError(f"Invalid JSON for {field_name}: {exc}") from exc
    return value


def clean_str_list(value: Any, field_name: str) -> list[str]:
    parsed = parse_json_field(value, [], field_name)
    if isinstance(parsed, str):
        items = [part.strip() for part in parsed.split(",") if part.strip()]
    elif isinstance(parsed, (list, tuple, set)):
        items = [str(item).strip() for item in parsed if str(item).strip()]
    else:
        raise ValueError(f"{field_name} must be a list or comma-separated string")
    return list(dict.fromkeys(items))


def normalize_run(raw: dict[str, Any]) -> dict[str, Any]:
    run_id = str(raw.get("run_id", "")).strip()
    if not run_id:
        raise ValueError("run_id is required")
    domain = str(raw.get("domain", "")).strip()
    if not domain:
        raise ValueError("domain is required")
    verdict = str(raw.get("verdict", "")).strip().upper()
    if verdict not in VALID_VERDICTS:
        raise ValueError(
            f"verdict must be one of {sorted(VALID_VERDICTS)}, got {verdict!r}"
        )
    params_obj = parse_json_field(
        raw.get("params", raw.get("params_json")), {}, "params"
    )
    metrics_obj = parse_json_field(
        raw.get("metrics", raw.get("metrics_json")), {}, "metrics"
    )
    artifacts = clean_str_list(
        raw.get("artifact_paths", raw.get("artifact_paths_json")), "artifact_paths"
    )
    p_hash = str(raw.get("params_hash", "")).strip() or compute_params_hash(params_obj)
    return {
        "run_id": run_id,
        "created_at": str(raw.get("created_at", "")).strip() or utc_now_iso(),
        "host": str(raw.get("host", "")).strip(),
        "git_sha": str(raw.get("git_sha", "")).strip(),
        "branch": str(raw.get("branch", "")).strip(),
        "engine": str(raw.get("engine", "")).strip(),
        "domain": domain,
        "pdk": str(raw.get("pdk", "")).strip(),
        "corner": str(raw.get("corner", "")).strip(),
        "params_hash": p_hash,
        "params_json": canonical_json(params_obj),
        "metrics_json": canonical_json(metrics_obj),
        "verdict": verdict,
        "artifact_paths_json": canonical_json(artifacts),
        "thread_link": str(raw.get("thread_link", "")).strip(),
        "notes": str(raw.get("notes", "")).strip(),
    }


def normalize_card(raw: dict[str, Any]) -> dict[str, Any]:
    card_id = str(raw.get("card_id", "")).strip()
    if not card_id:
        raise ValueError("card_id is required")
    kind = str(raw.get("kind", "")).strip().upper()
    if kind not in VALID_CARD_KINDS:
        raise ValueError(
            f"kind must be one of {sorted(VALID_CARD_KINDS)}, got {kind!r}"
        )
    domain = str(raw.get("domain", "")).strip()
    if not domain:
        raise ValueError("domain is required")
    title = str(raw.get("title", "")).strip()
    if not title:
        raise ValueError("title is required")
    summary = str(raw.get("summary", "")).strip()
    if not summary:
        raise ValueError("summary is required")
    reopen_condition = str(raw.get("reopen_condition", "")).strip()
    if kind == "DEAD" and not reopen_condition:
        raise ValueError(f"DEAD card {card_id!r} requires a non-empty reopen_condition")
    tags = [
        t.lower() for t in clean_str_list(raw.get("tags", raw.get("tags_json")), "tags")
    ]
    measured = parse_json_field(
        raw.get("measured", raw.get("measured_json")), {}, "measured"
    )
    evidence_ids = clean_str_list(
        raw.get("evidence_ids", raw.get("evidence_ids_json")), "evidence_ids"
    )
    return {
        "card_id": card_id,
        "kind": kind,
        "domain": domain,
        "tags_json": canonical_json(tags),
        "title": title,
        "summary": summary,
        "measured_json": canonical_json(measured),
        "root_cause": str(raw.get("root_cause", "")).strip(),
        "reopen_condition": reopen_condition,
        "evidence_ids_json": canonical_json(evidence_ids),
        "consensus": str(raw.get("consensus", "")).strip(),
        "validity_bounds": str(raw.get("validity_bounds", "")).strip(),
        "thread_link": str(raw.get("thread_link", "")).strip(),
        "updated_at": str(raw.get("updated_at", "")).strip() or utc_now_iso(),
    }


def normalize_edge(raw: dict[str, Any]) -> dict[str, Any]:
    src_id = str(raw.get("src_id", "")).strip()
    dst_id = str(raw.get("dst_id", "")).strip()
    if not src_id or not dst_id:
        raise ValueError("src_id and dst_id are required")
    relation = str(raw.get("relation", "")).strip().upper()
    if relation not in VALID_RELATIONS:
        raise ValueError(
            f"relation must be one of {sorted(VALID_RELATIONS)}, got {relation!r}"
        )
    return {
        "src_id": src_id,
        "dst_id": dst_id,
        "relation": relation,
        "notes": str(raw.get("notes", "")).strip(),
        "created_at": str(raw.get("created_at", "")).strip() or utc_now_iso(),
    }


def extract_tokens(value: Any) -> set[str]:
    text = canonical_json(value) if not isinstance(value, str) else value
    tokens: set[str] = set()
    for match in TOKEN_RE.findall(text.lower()):
        if len(match) >= 3 and match not in STOP_TOKENS:
            tokens.add(match)
            for part in re.split(r"[_./+-]+", match):
                if len(part) >= 3 and part not in STOP_TOKENS:
                    tokens.add(part)
    return tokens
