from __future__ import annotations

import hashlib
import json
import math
import re
import unicodedata
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

DEFAULT_DATA_ROOT = Path("/data/Dev/recant")
VALID_VERDICTS = frozenset(
    {"PASS", "FAIL", "BLOCK", "RUNAWAY", "CONDITIONAL", "INDEXED"}
)
FAILED_VERDICTS = frozenset({"FAIL", "BLOCK", "RUNAWAY"})
VALID_CARD_KINDS = frozenset({"WIN", "DEAD", "HYP"})
VALID_RELATIONS = frozenset(
    {"VERIFIED_BY", "REFUTED_BY", "FEEDS_INTO", "SUPERSEDES", "DUPLICATES"}
)
CARD_ID_RE = re.compile(r"^[A-Za-z0-9._-]+$")
NON_PHYSICAL_PARAM_KEYS = frozenset(
    {
        "rel_case",
        "tag",
        "run_tag",
        "run_id",
        "path",
        "artifact_path",
        "timestamp",
        "created_at",
        "file",
        "coil_json",
        "coil_id",
    }
)
PLACEHOLDER_REOPEN = frozenset(
    {
        "na",
        "n/a",
        "none",
        "null",
        "nil",
        "tbd",
        "todo",
        "unknown",
        "placeholder",
        "fixme",
        "empty",
        "never",
        "false",
        "true",
    }
)
GENERIC_STOP_TAGS = frozenset(
    {
        "supply",
        "tank",
        "vdd",
        "gf180",
        "gf180mcu",
        "asap7",
        "spice",
        "ngspice",
        "simulation",
        "coil",
        "mac",
        "engine1",
        "engine2",
        "engine3",
        "engine4",
        "virtual-lab",
        "layout",
        "magnetics",
        "thermal",
        "reversible-logic",
        "startup",
        "shuttle",
        "track1",
        "track2",
        "track3",
        "ferrite",
        "1mhz",
        "ramp",
        "edge",
        "oneshot",
        "tt",
        "ss",
        "ff",
        "pass",
        "fail",
        "run",
        "test",
        "true",
        "false",
        "none",
        "null",
    }
)


def paths_for_root(root: Path) -> tuple[Path, Path, Path, Path, Path, Path]:
    return (
        root / "lab.db",
        root / "lab_runs.jsonl",
        root / "lab_cards.jsonl",
        root / "lab_edges.jsonl",
        root / "cards",
        root / ".lab.lock",
    )


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def canonical_json(obj: Any) -> str:
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=True)


def normalize_params(obj: Any) -> Any:
    if isinstance(obj, dict):
        out: dict[str, Any] = {}
        for raw_k, raw_v in obj.items():
            key = str(raw_k).strip().lower()
            if not key or key in NON_PHYSICAL_PARAM_KEYS or raw_v is None:
                continue
            val = normalize_params(raw_v)
            if val == "":
                continue
            out[key] = val
        return out
    if isinstance(obj, (list, tuple)):
        return [normalize_params(item) for item in obj]
    if isinstance(obj, bool):
        return obj
    if isinstance(obj, int):
        return obj
    if isinstance(obj, float):
        if not math.isfinite(obj):
            raise ValueError(f"Non-finite float in params: {obj!r}")
        return int(obj) if obj.is_integer() else obj
    if isinstance(obj, str):
        return obj.strip()
    return obj


def _check_finite_json(obj: Any, field_name: str) -> None:
    if isinstance(obj, dict):
        for v in obj.values():
            _check_finite_json(v, field_name)
    elif isinstance(obj, (list, tuple)):
        for item in obj:
            _check_finite_json(item, field_name)
    elif isinstance(obj, float) and not math.isfinite(obj):
        raise ValueError(f"Non-finite float in {field_name}: {obj!r}")


def compute_params_hash(params: Any) -> str:
    return hashlib.sha256(
        canonical_json(normalize_params(params)).encode("utf-8")
    ).hexdigest()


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


def _strip_invisible(text: str) -> str:
    chars = [ch for ch in text if unicodedata.category(ch) not in ("Cf", "Cc")]
    return "".join(chars).strip()


def validate_meaningful_text(value: Any, field_name: str) -> str:
    if not isinstance(value, str):
        raise ValueError(
            f"{field_name} must be a non-empty string, got {type(value).__name__}"
        )
    cleaned = _strip_invisible(value)
    alnum_count = sum(1 for ch in cleaned if ch.isalnum())
    low_compact = re.sub(r"[\s._-]+", "", cleaned.lower())
    if (
        not cleaned
        or alnum_count < 8
        or cleaned.lower() in PLACEHOLDER_REOPEN
        or low_compact in PLACEHOLDER_REOPEN
    ):
        raise ValueError(
            f"{field_name} requires meaningful non-placeholder text (>= 8 alnum chars)"
        )
    return cleaned


def validate_card_id(value: Any) -> str:
    if not isinstance(value, str):
        raise ValueError("card_id must be a string")
    card_id = value.strip()
    if (
        not card_id
        or not CARD_ID_RE.fullmatch(card_id)
        or ".." in card_id
        or card_id in (".", "..")
    ):
        raise ValueError(
            f"Invalid card_id {card_id!r}: must match ^[A-Za-z0-9._-]+$ without '..'"
        )
    return card_id


def normalize_run(raw: dict[str, Any]) -> dict[str, Any]:
    if not isinstance(raw, dict):
        raise ValueError("run record must be a JSON object")
    run_id = str(raw.get("run_id", "")).strip()
    if not run_id or any(ch in run_id for ch in ("\n", "\r", "\x00")):
        raise ValueError("run_id is required and cannot contain control characters")
    domain = str(raw.get("domain", "")).strip()
    if not domain:
        raise ValueError("domain is required")
    verdict = str(raw.get("verdict", "")).strip().upper()
    if verdict not in VALID_VERDICTS:
        raise ValueError(
            f"verdict must be one of {sorted(VALID_VERDICTS)}, got {verdict!r}"
        )
    params_obj = normalize_params(
        parse_json_field(raw.get("params", raw.get("params_json")), {}, "params")
    )
    metrics_obj = parse_json_field(
        raw.get("metrics", raw.get("metrics_json")), {}, "metrics"
    )
    _check_finite_json(metrics_obj, "metrics")
    artifacts = clean_str_list(
        raw.get("artifact_paths", raw.get("artifact_paths_json")), "artifact_paths"
    )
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
        "params_hash": compute_params_hash(params_obj),
        "params_json": canonical_json(params_obj),
        "metrics_json": canonical_json(metrics_obj),
        "verdict": verdict,
        "artifact_paths_json": canonical_json(artifacts),
        "thread_link": str(raw.get("thread_link", "")).strip(),
        "notes": str(raw.get("notes", "")).strip(),
    }


def normalize_card(raw: dict[str, Any]) -> dict[str, Any]:
    if not isinstance(raw, dict):
        raise ValueError("card record must be a JSON object")
    card_id = validate_card_id(raw.get("card_id", ""))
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
    raw_rc = raw.get("reopen_condition", "")
    if kind == "DEAD":
        reopen_condition = validate_meaningful_text(
            raw_rc, f"DEAD card {card_id!r} reopen_condition"
        )
    else:
        reopen_condition = raw_rc.strip() if isinstance(raw_rc, str) else ""
    tags = [
        t.lower() for t in clean_str_list(raw.get("tags", raw.get("tags_json")), "tags")
    ]
    measured = parse_json_field(
        raw.get("measured", raw.get("measured_json")), {}, "measured"
    )
    _check_finite_json(measured, "measured")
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
    if not isinstance(raw, dict):
        raise ValueError("edge record must be a JSON object")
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
