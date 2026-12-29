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
    from scripts.lab import schema
except ImportError:
    import schema

SCHEMA_SQL = """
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
REQUIRED_TABLES = frozenset({"runs", "cards", "edges"})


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


def require_initialized_db(root: Path) -> Path:
    db_path, runs_jsonl, cards_jsonl, edges_jsonl, _, _ = schema.paths_for_root(root)
    if not db_path.exists():
        has_mirrors = any(
            p.exists() and p.stat().st_size > 0
            for p in (runs_jsonl, cards_jsonl, edges_jsonl)
        )
        hint = "JSONL mirrors exist; run rebuild" if has_mirrors else "run init first"
        raise ValueError(f"Lab DB missing at {db_path} ({hint})")
    try:
        with connect(db_path, wal=False) as conn:
            found = {
                r[0]
                for r in conn.execute(
                    "SELECT name FROM sqlite_master WHERE type='table'"
                ).fetchall()
            }
            missing = REQUIRED_TABLES - found
            if missing:
                raise ValueError(
                    f"Uninitialized lab DB at {db_path}: missing tables {sorted(missing)}"
                )
    except sqlite3.DatabaseError as exc:
        raise ValueError(f"Corrupt lab DB at {db_path}: {exc}") from exc
    return db_path


def ensure_store_locked(root: Path) -> dict[str, str]:
    db_path, runs_jsonl, cards_jsonl, edges_jsonl, cards_dir, _ = schema.paths_for_root(
        root
    )
    root.mkdir(parents=True, exist_ok=True)
    cards_dir.mkdir(parents=True, exist_ok=True)
    with connect(db_path) as conn:
        conn.executescript(SCHEMA_SQL)
        conn.commit()
    for mirror in (runs_jsonl, cards_jsonl, edges_jsonl):
        mirror.touch(exist_ok=True)
    return {
        "root": str(root),
        "db_path": str(db_path),
        "runs_jsonl": str(runs_jsonl),
        "cards_jsonl": str(cards_jsonl),
        "edges_jsonl": str(edges_jsonl),
        "cards_dir": str(cards_dir),
    }


def init_store(root: Path) -> dict[str, str]:
    with store_lock(root):
        return ensure_store_locked(root)


def append_jsonl_durable(path: Path, record: dict[str, Any]) -> None:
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


def write_card_file(cards_dir: Path, card: dict[str, Any]) -> Path:
    schema.validate_card_id(card["card_id"])
    cards_dir.mkdir(parents=True, exist_ok=True)
    target = cards_dir / f"{card['card_id']}.json"
    pretty = {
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
    fd, tmp_name = tempfile.mkstemp(
        prefix=f".{card['card_id']}.", suffix=".tmp", dir=str(cards_dir)
    )
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(pretty, fh, indent=2, sort_keys=True)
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


def jsonl_id_set(path: Path, keys: tuple[str, ...]) -> set[tuple[str, ...]]:
    out: set[tuple[str, ...]] = set()
    if not path.exists() or path.stat().st_size == 0:
        return out
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            stripped = line.strip()
            if not stripped:
                continue
            try:
                rec = json.loads(stripped)
            except json.JSONDecodeError:
                continue
            if isinstance(rec, dict) and all(k in rec for k in keys):
                out.add(tuple(str(rec[k]) for k in keys))
    return out


def log_run_locked(
    root: Path,
    conn: sqlite3.Connection,
    raw_run: dict[str, Any],
    *,
    force: bool = False,
    reopen_reason: str = "",
    preserve_existing: bool = False,
    known_jsonl_ids: set[tuple[str, ...]] | None = None,
) -> dict[str, Any]:
    rec = schema.normalize_run(raw_run)
    runs_jsonl = schema.paths_for_root(root)[1]
    key = (rec["run_id"],)
    existing = conn.execute("SELECT * FROM runs WHERE run_id = ?", key).fetchone()
    if existing is not None and preserve_existing:
        if known_jsonl_ids is not None and key not in known_jsonl_ids:
            append_jsonl_durable(runs_jsonl, dict(existing))
            known_jsonl_ids.add(key)
        return {"run": dict(existing), "changed": False, "preserved": True}
    if (
        existing is not None
        and existing["verdict"] in schema.FAILED_VERDICTS
        and rec["verdict"] == "PASS"
    ):
        if not force:
            raise ValueError(
                f"Refusing to flip failed run {rec['run_id']} ({existing['verdict']}) "
                "to PASS; pass --force and --reopen-reason"
            )
        reason = schema.validate_meaningful_text(reopen_reason, "reopen_reason")
        rec["notes"] = (
            f"{rec['notes']} [reopened: {reason}]".strip()
            if rec["notes"]
            else f"[reopened: {reason}]"
        )
    if _same_fields(existing, rec, {"created_at"}):
        present = (
            key in known_jsonl_ids
            if known_jsonl_ids is not None
            else key in jsonl_id_set(runs_jsonl, ("run_id",))
        )
        if not present:
            append_jsonl_durable(runs_jsonl, rec)
            if known_jsonl_ids is not None:
                known_jsonl_ids.add(key)
        return {"run": rec, "changed": False, "preserved": False}
    append_jsonl_durable(runs_jsonl, rec)
    if known_jsonl_ids is not None:
        known_jsonl_ids.add(key)
    upsert_row(conn, "runs", RUN_COLS, rec)
    return {"run": rec, "changed": True, "preserved": False}


def log_run(
    root: Path,
    raw_run: dict[str, Any],
    *,
    force: bool = False,
    reopen_reason: str = "",
) -> dict[str, Any]:
    with store_lock(root):
        ensure_store_locked(root)
        with connect(schema.paths_for_root(root)[0]) as conn:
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
    known_jsonl_ids: set[tuple[str, ...]] | None = None,
) -> dict[str, Any]:
    card_id = schema.validate_card_id(raw_card.get("card_id", ""))
    _, _, cards_jsonl, _, cards_dir, _ = schema.paths_for_root(root)
    key = (card_id,)
    existing = conn.execute("SELECT * FROM cards WHERE card_id = ?", key).fetchone()
    card_path = cards_dir / f"{card_id}.json"
    if existing is not None and preserve_existing:
        if known_jsonl_ids is not None and key not in known_jsonl_ids:
            append_jsonl_durable(cards_jsonl, dict(existing))
            known_jsonl_ids.add(key)
        if not card_path.exists():
            write_card_file(cards_dir, dict(existing))
        return {
            "card": dict(existing),
            "changed": False,
            "preserved": True,
            "card_path": str(card_path),
        }
    merged = dict(raw_card)
    if existing is not None and "tags" not in merged and "tags_json" not in merged:
        merged["tags_json"] = existing["tags_json"]
    rec = schema.normalize_card(merged)
    if existing is not None and existing["kind"] == "DEAD" and rec["kind"] != "DEAD":
        if not force:
            raise ValueError(
                f"Refusing to downgrade DEAD card {card_id} to {rec['kind']}; "
                "pass --force and --reopen-reason"
            )
        reason = schema.validate_meaningful_text(reopen_reason, "reopen_reason")
        rec["reopen_condition"] = reason
    if _same_fields(existing, rec, {"updated_at"}):
        present = (
            key in known_jsonl_ids
            if known_jsonl_ids is not None
            else key in jsonl_id_set(cards_jsonl, ("card_id",))
        )
        if not present:
            append_jsonl_durable(cards_jsonl, rec)
            if known_jsonl_ids is not None:
                known_jsonl_ids.add(key)
        if not card_path.exists():
            write_card_file(cards_dir, rec)
        return {
            "card": rec,
            "changed": False,
            "preserved": False,
            "card_path": str(card_path),
        }
    append_jsonl_durable(cards_jsonl, rec)
    if known_jsonl_ids is not None:
        known_jsonl_ids.add(key)
    write_card_file(cards_dir, rec)
    upsert_row(conn, "cards", CARD_COLS, rec)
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
        ensure_store_locked(root)
        with connect(schema.paths_for_root(root)[0]) as conn:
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
    known_jsonl_edges: set[tuple[str, ...]] | None = None,
) -> dict[str, Any]:
    rec = schema.normalize_edge(raw_edge)
    edges_jsonl = schema.paths_for_root(root)[3]
    key = (rec["src_id"], rec["dst_id"], rec["relation"])
    existing = conn.execute(
        "SELECT * FROM edges WHERE src_id = ? AND dst_id = ? AND relation = ?",
        key,
    ).fetchone()
    if _same_fields(existing, rec, {"created_at"}):
        present = (
            key in known_jsonl_edges
            if known_jsonl_edges is not None
            else key in jsonl_id_set(edges_jsonl, ("src_id", "dst_id", "relation"))
        )
        if not present:
            append_jsonl_durable(edges_jsonl, rec)
            if known_jsonl_edges is not None:
                known_jsonl_edges.add(key)
        return {"edge": rec, "changed": False}
    append_jsonl_durable(edges_jsonl, rec)
    if known_jsonl_edges is not None:
        known_jsonl_edges.add(key)
    upsert_row(conn, "edges", EDGE_COLS, rec)
    return {"edge": rec, "changed": True}


def link_records(root: Path, raw_edge: dict[str, Any]) -> dict[str, Any]:
    with store_lock(root):
        ensure_store_locked(root)
        with connect(schema.paths_for_root(root)[0]) as conn:
            res = link_records_locked(root, conn, raw_edge)
            conn.commit()
            return res
