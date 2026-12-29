from __future__ import annotations

from contextlib import contextmanager
import fcntl
import json
import os
import sqlite3
import tempfile
from collections.abc import Iterator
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


@contextmanager
def connect(db_path: Path) -> Iterator[sqlite3.Connection]:
    conn = sqlite3.connect(str(db_path), timeout=10.0)
    conn.row_factory = sqlite3.Row
    try:
        conn.execute("PRAGMA journal_mode=WAL;")
        conn.execute("PRAGMA busy_timeout=10000;")
        conn.execute("PRAGMA synchronous=NORMAL;")
        conn.execute("PRAGMA foreign_keys=ON;")
        yield conn
    finally:
        conn.close()


def init_store(root: Path) -> dict[str, str]:
    db_path, runs_jsonl, cards_jsonl, edges_jsonl, cards_dir = schema.paths_for_root(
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


def _append_jsonl(path: Path, record: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    line = schema.canonical_json(record) + "\n"
    with open(path, "a", encoding="utf-8") as fh:
        fcntl.flock(fh.fileno(), fcntl.LOCK_EX)
        try:
            fh.write(line)
            fh.flush()
        finally:
            fcntl.flock(fh.fileno(), fcntl.LOCK_UN)


def _write_card_file(cards_dir: Path, card: dict[str, Any]) -> Path:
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


def _upsert(
    conn: sqlite3.Connection, table: str, cols: tuple[str, ...], rec: dict[str, Any]
) -> None:
    placeholders = ", ".join("?" for _ in cols)
    col_names = ", ".join(cols)
    conn.execute(
        f"INSERT OR REPLACE INTO {table} ({col_names}) VALUES ({placeholders})",
        [rec[c] for c in cols],
    )


def log_run(root: Path, raw_run: dict[str, Any]) -> dict[str, Any]:
    rec = schema.normalize_run(raw_run)
    db_path, runs_jsonl, _, _, _ = schema.paths_for_root(root)
    if not db_path.exists():
        init_store(root)
    changed = True
    with connect(db_path) as conn:
        existing = conn.execute(
            "SELECT * FROM runs WHERE run_id = ?", (rec["run_id"],)
        ).fetchone()
        if _same_fields(existing, rec, {"created_at"}):
            changed = False
        else:
            _upsert(conn, "runs", RUN_COLS, rec)
            conn.commit()
    if changed:
        _append_jsonl(runs_jsonl, rec)
    return {"run": rec, "changed": changed}


def log_card(root: Path, raw_card: dict[str, Any]) -> dict[str, Any]:
    rec = schema.normalize_card(raw_card)
    db_path, _, cards_jsonl, _, cards_dir = schema.paths_for_root(root)
    if not db_path.exists():
        init_store(root)
    changed = True
    with connect(db_path) as conn:
        existing = conn.execute(
            "SELECT * FROM cards WHERE card_id = ?", (rec["card_id"],)
        ).fetchone()
        if _same_fields(existing, rec, {"updated_at"}):
            changed = False
        else:
            _upsert(conn, "cards", CARD_COLS, rec)
            conn.commit()
    card_path = cards_dir / f"{rec['card_id']}.json"
    if changed or not card_path.exists():
        _write_card_file(cards_dir, rec)
    if changed:
        _append_jsonl(cards_jsonl, rec)
    return {"card": rec, "changed": changed, "card_path": str(card_path)}


def link_records(root: Path, raw_edge: dict[str, Any]) -> dict[str, Any]:
    rec = schema.normalize_edge(raw_edge)
    db_path, _, _, edges_jsonl, _ = schema.paths_for_root(root)
    if not db_path.exists():
        init_store(root)
    changed = True
    with connect(db_path) as conn:
        existing = conn.execute(
            "SELECT * FROM edges WHERE src_id = ? AND dst_id = ? AND relation = ?",
            (rec["src_id"], rec["dst_id"], rec["relation"]),
        ).fetchone()
        if _same_fields(existing, rec, {"created_at"}):
            changed = False
        else:
            _upsert(conn, "edges", EDGE_COLS, rec)
            conn.commit()
    if changed:
        _append_jsonl(edges_jsonl, rec)
    return {"edge": rec, "changed": changed}


def _iter_jsonl(path: Path) -> list[dict[str, Any]]:
    if not path.exists():
        return []
    rows: list[dict[str, Any]] = []
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            stripped = line.strip()
            if stripped:
                rows.append(json.loads(stripped))
    return rows


def rebuild_db(root: Path) -> dict[str, int]:
    db_path, runs_jsonl, cards_jsonl, edges_jsonl, cards_dir = schema.paths_for_root(
        root
    )
    for suffix in ("", "-wal", "-shm"):
        p = Path(f"{db_path}{suffix}")
        if p.exists():
            p.unlink()
    init_store(root)
    replayed = {"runs": 0, "cards": 0, "edges": 0}
    with connect(db_path) as conn:
        for raw in _iter_jsonl(runs_jsonl):
            _upsert(conn, "runs", RUN_COLS, schema.normalize_run(raw))
            replayed["runs"] += 1
        cards_seen: set[str] = set()
        for raw in _iter_jsonl(cards_jsonl):
            rec = schema.normalize_card(raw)
            _upsert(conn, "cards", CARD_COLS, rec)
            cards_seen.add(rec["card_id"])
            replayed["cards"] += 1
        if cards_dir.exists():
            for card_file in sorted(cards_dir.glob("*.json")):
                with open(card_file, encoding="utf-8") as fh:
                    rec = schema.normalize_card(json.load(fh))
                if rec["card_id"] not in cards_seen:
                    _upsert(conn, "cards", CARD_COLS, rec)
                    cards_seen.add(rec["card_id"])
                    replayed["cards"] += 1
        for raw in _iter_jsonl(edges_jsonl):
            _upsert(conn, "edges", EDGE_COLS, schema.normalize_edge(raw))
            replayed["edges"] += 1
        conn.commit()
        return {
            "replayed_runs": replayed["runs"],
            "replayed_cards": replayed["cards"],
            "replayed_edges": replayed["edges"],
            "runs": conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0],
            "cards": conn.execute("SELECT COUNT(*) FROM cards").fetchone()[0],
            "edges": conn.execute("SELECT COUNT(*) FROM edges").fetchone()[0],
        }
