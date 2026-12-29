from __future__ import annotations

from collections.abc import Iterator
from contextlib import contextmanager
import fcntl
import json
import os
import sqlite3
import tempfile
from pathlib import Path
from typing import Any

try:
    from scripts.lab import schema, store_sync
except ImportError:
    import schema
    import store_sync

STORE_META_SQL = """
CREATE TABLE IF NOT EXISTS store_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"""

SCHEMA_SQL = (
    """
CREATE TABLE IF NOT EXISTS runs (
    run_id TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    host TEXT NOT NULL,
    git_sha TEXT NOT NULL,
    branch TEXT NOT NULL,
    engine TEXT NOT NULL,
    domain TEXT NOT NULL,
    pdk TEXT NOT NULL,
    corner TEXT NOT NULL,
    params_hash TEXT NOT NULL,
    params_json TEXT NOT NULL,
    metrics_json TEXT NOT NULL,
    verdict TEXT NOT NULL,
    artifact_paths_json TEXT NOT NULL,
    thread_link TEXT NOT NULL,
    notes TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS edges (
    src_id TEXT NOT NULL,
    dst_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    notes TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (src_id, dst_id, relation)
);

CREATE TABLE IF NOT EXISTS cards (
    card_id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    domain TEXT NOT NULL,
    tags_json TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    measured_json TEXT NOT NULL,
    root_cause TEXT NOT NULL,
    reopen_condition TEXT NOT NULL,
    evidence_ids_json TEXT NOT NULL,
    consensus TEXT NOT NULL,
    validity_bounds TEXT NOT NULL,
    thread_link TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_runs_domain ON runs(domain);
CREATE INDEX IF NOT EXISTS idx_runs_params_hash ON runs(params_hash);
CREATE INDEX IF NOT EXISTS idx_runs_verdict ON runs(verdict);
CREATE INDEX IF NOT EXISTS idx_cards_kind ON cards(kind);
CREATE INDEX IF NOT EXISTS idx_cards_domain ON cards(domain);
CREATE INDEX IF NOT EXISTS idx_edges_src ON edges(src_id);
CREATE INDEX IF NOT EXISTS idx_edges_dst ON edges(dst_id);
"""
    + STORE_META_SQL
)

RUN_COLS = (
    "run_id",
    "created_at",
    "host",
    "git_sha",
    "branch",
    "engine",
    "domain",
    "pdk",
    "corner",
    "params_hash",
    "params_json",
    "metrics_json",
    "verdict",
    "artifact_paths_json",
    "thread_link",
    "notes",
)
CARD_COLS = (
    "card_id",
    "kind",
    "domain",
    "tags_json",
    "title",
    "summary",
    "measured_json",
    "root_cause",
    "reopen_condition",
    "evidence_ids_json",
    "consensus",
    "validity_bounds",
    "thread_link",
    "updated_at",
)
EDGE_COLS = ("src_id", "dst_id", "relation", "notes", "created_at")
REQUIRED_TABLES = frozenset({"runs", "cards", "edges", "store_meta"})
PRESERVED_CARD_SCALARS = (
    "domain",
    "title",
    "summary",
    "root_cause",
    "reopen_condition",
    "consensus",
    "validity_bounds",
    "thread_link",
)


@contextmanager
def store_lock(root: Path, *, shared: bool = False) -> Iterator[None]:
    lock_path = schema.paths_for_root(root)[5]
    if shared:
        if not lock_path.exists():
            yield
            return
        with open(lock_path, "r", encoding="utf-8") as fh:
            fcntl.flock(fh.fileno(), fcntl.LOCK_SH)
            try:
                yield
            finally:
                fcntl.flock(fh.fileno(), fcntl.LOCK_UN)
        return
    root.mkdir(parents=True, exist_ok=True)
    with open(lock_path, "a+", encoding="utf-8") as fh:
        fcntl.flock(fh.fileno(), fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(fh.fileno(), fcntl.LOCK_UN)


@contextmanager
def connect(db_path: Path, *, wal: bool = True) -> Iterator[sqlite3.Connection]:
    conn = sqlite3.connect(str(db_path), timeout=10.0)
    conn.row_factory = sqlite3.Row
    try:
        if wal:
            conn.execute("PRAGMA journal_mode=WAL;")
        conn.execute("PRAGMA busy_timeout=10000;")
        conn.execute("PRAGMA synchronous=NORMAL;")
        conn.execute("PRAGMA foreign_keys=ON;")
        yield conn
    finally:
        conn.close()


def init_store(root: Path) -> dict[str, str]:
    with store_lock(root):
        store_sync.ensure_ready_for_write_locked(root)
        db_path, runs_j, cards_j, edges_j, cards_dir, _ = schema.paths_for_root(root)
        return {
            "root": str(root),
            "db_path": str(db_path),
            "runs_jsonl": str(runs_j),
            "cards_jsonl": str(cards_j),
            "edges_jsonl": str(edges_j),
            "cards_dir": str(cards_dir),
        }


def append_jsonl_durable(path: Path, record: dict[str, Any]) -> int:
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = (schema.canonical_json(record) + "\n").encode("utf-8")
    with open(path, "a+b") as fh:
        fh.seek(0, os.SEEK_END)
        if fh.tell() > 0:
            fh.seek(-1, os.SEEK_END)
            if fh.read(1) != b"\n":
                fh.write(b"\n")
        fh.write(payload)
        fh.flush()
        os.fsync(fh.fileno())
        return int(fh.tell())


def card_pretty_payload(card: dict[str, Any]) -> dict[str, Any]:
    return {
        "card_id": card["card_id"],
        "kind": card["kind"],
        "domain": card["domain"],
        "tags": json.loads(card["tags_json"]),
        "title": card["title"],
        "summary": card["summary"],
        "measured": json.loads(card["measured_json"]),
        "root_cause": card["root_cause"],
        "reopen_condition": card["reopen_condition"],
        "evidence_ids": json.loads(card["evidence_ids_json"]),
        "consensus": card["consensus"],
        "validity_bounds": card["validity_bounds"],
        "thread_link": card["thread_link"],
        "updated_at": card["updated_at"],
    }


def write_card_file(cards_dir: Path, card: dict[str, Any]) -> Path:
    schema.validate_card_id(card["card_id"])
    cards_dir.mkdir(parents=True, exist_ok=True)
    target = cards_dir / f"{card['card_id']}.json"
    fd, tmp_name = tempfile.mkstemp(
        prefix=f".{card['card_id']}.", suffix=".tmp", dir=str(cards_dir)
    )
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(card_pretty_payload(card), fh, indent=2, sort_keys=True)
            fh.write("\n")
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_name, target)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise
    return target


def _same_fields(
    row: sqlite3.Row | None, record: dict[str, Any], ignore_keys: set[str]
) -> bool:
    if row is None:
        return False
    return all(row[k] == record[k] for k in record if k not in ignore_keys)


def upsert_row(
    conn: sqlite3.Connection, table: str, cols: tuple[str, ...], rec: dict[str, Any]
) -> None:
    placeholders = ", ".join("?" for _ in cols)
    col_names = ", ".join(cols)
    conn.execute(
        f"INSERT OR REPLACE INTO {table} ({col_names}) VALUES ({placeholders})",
        [rec[c] for c in cols],
    )


def _rule_sigs(measured_json: str) -> set[str]:
    parsed = json.loads(measured_json)
    if not isinstance(parsed, dict):
        return set()
    rules = parsed.get("match_rules")
    if not isinstance(rules, list):
        return set()
    sigs: set[str] = set()
    for rule in rules:
        if isinstance(rule, dict) and isinstance(rule.get("all"), list):
            sigs.add(schema.canonical_json(rule["all"]))
    return sigs


def check_run_guard(
    existing: sqlite3.Row | None,
    rec: dict[str, Any],
    *,
    force: bool,
    reopen_reason: str,
) -> None:
    if existing is None or existing["verdict"] not in schema.FAILED_VERDICTS:
        return
    reasons: list[str] = []
    if rec["verdict"] not in schema.FAILED_VERDICTS:
        reasons.append(f"verdict change {existing['verdict']} -> {rec['verdict']}")
    if (
        rec["params_hash"] != existing["params_hash"]
        or rec["params_json"] != existing["params_json"]
    ):
        reasons.append("mutating physical params of failed run")
    if not reasons:
        return
    if not force:
        raise ValueError(
            f"Refusing to weaken failed run {rec['run_id']} ({'; '.join(reasons)}); "
            "pass --force and --reopen-reason"
        )
    validated = schema.validate_meaningful_text(reopen_reason, "reopen_reason")
    rec["notes"] = (
        f"{rec['notes']} [reopened: {validated}]".strip()
        if rec["notes"]
        else f"[reopened: {validated}]"
    )


def merge_card_update(
    existing: sqlite3.Row | None, raw_card: dict[str, Any]
) -> dict[str, Any]:
    merged = dict(raw_card)
    if existing is None:
        return merged
    if "kind" not in merged or merged["kind"] is None:
        merged["kind"] = existing["kind"]
    for field in PRESERVED_CARD_SCALARS:
        if field not in merged or merged[field] is None:
            merged[field] = existing[field]
    for obj_key, json_key in (
        ("tags", "tags_json"),
        ("measured", "measured_json"),
        ("evidence_ids", "evidence_ids_json"),
    ):
        if obj_key not in merged and json_key not in merged:
            merged[json_key] = existing[json_key]
    return merged


def check_card_guard(
    existing: sqlite3.Row | None,
    rec: dict[str, Any],
    *,
    force: bool,
    reopen_reason: str,
) -> None:
    if existing is None or existing["kind"] != "DEAD":
        return
    reasons: list[str] = []
    if rec["kind"] != "DEAD":
        reasons.append(f"downgrade DEAD -> {rec['kind']}")
    if rec["domain"].lower() != existing["domain"].lower():
        reasons.append(f"domain change {existing['domain']} -> {rec['domain']}")
    old_tags = set(json.loads(existing["tags_json"]))
    new_tags = set(json.loads(rec["tags_json"]))
    if old_tags - new_tags:
        reasons.append(f"removed tags {sorted(old_tags - new_tags)}")
    old_rules = _rule_sigs(existing["measured_json"])
    new_rules = _rule_sigs(rec["measured_json"])
    if old_rules - new_rules:
        reasons.append("removed or weakened match_rules")
    if not reasons:
        return
    if not force:
        raise ValueError(
            f"Refusing to weaken DEAD card {rec['card_id']} ({'; '.join(reasons)}); "
            "pass --force and --reopen-reason"
        )
    validated = schema.validate_meaningful_text(reopen_reason, "reopen_reason")
    if rec["kind"] != "DEAD":
        rec["reopen_condition"] = validated


def log_run_locked(
    root: Path,
    conn: sqlite3.Connection,
    raw_run: dict[str, Any],
    *,
    force: bool = False,
    reopen_reason: str = "",
    preserve_existing: bool = False,
) -> dict[str, Any]:
    rec = schema.normalize_run(raw_run)
    runs_jsonl = schema.paths_for_root(root)[1]
    existing = conn.execute(
        "SELECT * FROM runs WHERE run_id = ?", (rec["run_id"],)
    ).fetchone()
    if existing is not None and preserve_existing:
        return {"run": dict(existing), "changed": False, "preserved": True}
    check_run_guard(existing, rec, force=force, reopen_reason=reopen_reason)
    if _same_fields(existing, rec, {"created_at"}):
        return {"run": rec, "changed": False, "preserved": False}
    new_offset = append_jsonl_durable(runs_jsonl, rec)
    upsert_row(conn, "runs", RUN_COLS, rec)
    store_sync.write_offset(conn, "runs_offset", new_offset)
    return {"run": rec, "changed": True, "preserved": False}


def log_run(
    root: Path,
    raw_run: dict[str, Any],
    *,
    force: bool = False,
    reopen_reason: str = "",
) -> dict[str, Any]:
    with store_lock(root):
        db_path = store_sync.ensure_ready_for_write_locked(root)
        with connect(db_path) as conn:
            res = log_run_locked(
                root, conn, raw_run, force=force, reopen_reason=reopen_reason
            )
            conn.commit()
            return res


def log_card_locked(
    root: Path,
    conn: sqlite3.Connection,
    raw_card: dict[str, Any],
    *,
    force: bool = False,
    reopen_reason: str = "",
    preserve_existing: bool = False,
) -> dict[str, Any]:
    card_id = schema.validate_card_id(raw_card.get("card_id", ""))
    _, _, cards_jsonl, _, cards_dir, _ = schema.paths_for_root(root)
    existing = conn.execute(
        "SELECT * FROM cards WHERE card_id = ?", (card_id,)
    ).fetchone()
    card_path = cards_dir / f"{card_id}.json"
    if existing is not None and preserve_existing:
        if not card_path.exists():
            write_card_file(cards_dir, dict(existing))
        return {
            "card": dict(existing),
            "changed": False,
            "preserved": True,
            "card_path": str(card_path),
        }
    rec = schema.normalize_card(merge_card_update(existing, raw_card))
    check_card_guard(existing, rec, force=force, reopen_reason=reopen_reason)
    if _same_fields(existing, rec, {"updated_at"}):
        if not card_path.exists():
            write_card_file(cards_dir, rec)
        return {
            "card": rec,
            "changed": False,
            "preserved": False,
            "card_path": str(card_path),
        }
    new_offset = append_jsonl_durable(cards_jsonl, rec)
    write_card_file(cards_dir, rec)
    upsert_row(conn, "cards", CARD_COLS, rec)
    store_sync.write_offset(conn, "cards_offset", new_offset)
    return {
        "card": rec,
        "changed": True,
        "preserved": False,
        "card_path": str(card_path),
    }


def log_card(
    root: Path,
    raw_card: dict[str, Any],
    *,
    force: bool = False,
    reopen_reason: str = "",
) -> dict[str, Any]:
    with store_lock(root):
        db_path = store_sync.ensure_ready_for_write_locked(root)
        with connect(db_path) as conn:
            res = log_card_locked(
                root, conn, raw_card, force=force, reopen_reason=reopen_reason
            )
            conn.commit()
            return res


def link_records_locked(
    root: Path,
    conn: sqlite3.Connection,
    raw_edge: dict[str, Any],
    *,
    preserve_existing: bool = False,
) -> dict[str, Any]:
    rec = schema.normalize_edge(raw_edge)
    edges_jsonl = schema.paths_for_root(root)[3]
    key = (rec["src_id"], rec["dst_id"], rec["relation"])
    existing = conn.execute(
        "SELECT * FROM edges WHERE src_id = ? AND dst_id = ? AND relation = ?",
        key,
    ).fetchone()
    if existing is not None and preserve_existing:
        return {"edge": dict(existing), "changed": False, "preserved": True}
    if _same_fields(existing, rec, {"created_at"}):
        return {"edge": rec, "changed": False, "preserved": False}
    new_offset = append_jsonl_durable(edges_jsonl, rec)
    upsert_row(conn, "edges", EDGE_COLS, rec)
    store_sync.write_offset(conn, "edges_offset", new_offset)
    return {"edge": rec, "changed": True, "preserved": False}


def link_records(root: Path, raw_edge: dict[str, Any]) -> dict[str, Any]:
    with store_lock(root):
        db_path = store_sync.ensure_ready_for_write_locked(root)
        with connect(db_path) as conn:
            res = link_records_locked(root, conn, raw_edge)
            conn.commit()
            return res
