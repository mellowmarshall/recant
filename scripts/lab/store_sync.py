from __future__ import annotations

import json
import sqlite3
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, schema
except ImportError:
    import db
    import schema

META_KEYS = (
    ("runs", "runs_offset", 1),
    ("cards", "cards_offset", 2),
    ("edges", "edges_offset", 3),
)


def has_nonempty_mirrors(root: Path) -> bool:
    _, runs_j, cards_j, edges_j, _, _ = schema.paths_for_root(root)
    return any(p.exists() and p.stat().st_size > 0 for p in (runs_j, cards_j, edges_j))


def read_offsets(conn: sqlite3.Connection) -> dict[str, int]:
    rows = conn.execute("SELECT key, value FROM store_meta").fetchall()
    meta = {str(r["key"]): str(r["value"]) for r in rows}
    return {mkey: int(meta[mkey]) if mkey in meta else -1 for _, mkey, _ in META_KEYS}


def write_offset(conn: sqlite3.Connection, meta_key: str, offset: int) -> None:
    conn.execute(
        "INSERT OR REPLACE INTO store_meta (key, value) VALUES (?, ?)",
        (meta_key, str(offset)),
    )


def write_all_offsets(root: Path, conn: sqlite3.Connection) -> None:
    paths = schema.paths_for_root(root)
    for _, meta_key, idx in META_KEYS:
        size = paths[idx].stat().st_size if paths[idx].exists() else 0
        write_offset(conn, meta_key, size)


def _check_tables(conn: sqlite3.Connection, db_path: Path) -> None:
    found = {
        r[0]
        for r in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table'"
        ).fetchall()
    }
    missing = db.REQUIRED_TABLES - found
    if missing:
        raise ValueError(
            f"Uninitialized lab DB at {db_path}: missing tables {sorted(missing)}"
        )


def _parse_tail_bytes(path: Path, raw_bytes: bytes) -> list[dict[str, Any]]:
    if not raw_bytes:
        return []
    if not raw_bytes.endswith(b"\n"):
        raise ValueError(
            f"{path.name}: unapplied trailing bytes lack newline (torn tail); run rebuild"
        )
    try:
        text = raw_bytes.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise ValueError(
            f"{path.name}: invalid UTF-8 in unapplied tail: {exc}"
        ) from exc
    out: list[dict[str, Any]] = []
    for idx, line in enumerate(text.splitlines(), 1):
        stripped = line.strip()
        if not stripped:
            continue
        try:
            obj = json.loads(stripped)
        except json.JSONDecodeError as exc:
            raise ValueError(
                f"{path.name}: corrupt unapplied tail line {idx}: {exc}"
            ) from exc
        if not isinstance(obj, dict):
            raise ValueError(
                f"{path.name}: corrupt unapplied tail line {idx}: expected object"
            )
        out.append(obj)
    return out


def _inspect_mirror_states(
    root: Path, conn: sqlite3.Connection
) -> list[tuple[str, str, Path, int, int]]:
    paths = schema.paths_for_root(root)
    offsets = read_offsets(conn)
    states: list[tuple[str, str, Path, int, int]] = []
    for tbl, meta_key, idx in META_KEYS:
        mpath = paths[idx]
        row_count = int(conn.execute(f"SELECT COUNT(*) FROM {tbl}").fetchone()[0])
        applied = offsets[meta_key]
        if not mpath.exists():
            if row_count > 0 or applied > 0:
                raise ValueError(
                    f"Required JSONL mirror {mpath.name} is missing while SQLite has "
                    f"{row_count} {tbl} rows (applied offset {applied}); run rebuild"
                )
            states.append((tbl, meta_key, mpath, max(applied, 0), 0))
            continue
        size = mpath.stat().st_size
        if applied < 0:
            if row_count > 0 and size == 0:
                raise ValueError(
                    f"JSONL mirror {mpath.name} is empty while SQLite has {row_count} "
                    f"{tbl} rows; run rebuild"
                )
            applied = 0
        elif size < applied:
            raise ValueError(
                f"JSONL mirror {mpath.name} truncated ({size} < applied offset {applied}); "
                "run rebuild"
            )
        elif row_count > 0 and size == 0:
            raise ValueError(
                f"JSONL mirror {mpath.name} is empty while SQLite has {row_count} "
                f"{tbl} rows; run rebuild"
            )
        states.append((tbl, meta_key, mpath, applied, size))
    return states


def reconcile_locked(root: Path, conn: sqlite3.Connection) -> bool:
    db_path = schema.paths_for_root(root)[0]
    cards_dir = schema.paths_for_root(root)[4]
    _check_tables(conn, db_path)
    states = _inspect_mirror_states(root, conn)
    pending: list[tuple[str, str, list[dict[str, Any]], int]] = []
    for tbl, meta_key, mpath, applied, size in states:
        if size > applied:
            with open(mpath, "rb") as fh:
                fh.seek(applied)
                tail = fh.read(size - applied)
            raw_recs = _parse_tail_bytes(mpath, tail)
            if tbl == "runs":
                norm = [schema.normalize_run(r) for r in raw_recs]
            elif tbl == "cards":
                norm = [schema.normalize_card(c) for c in raw_recs]
            else:
                norm = [schema.normalize_edge(e) for e in raw_recs]
            pending.append((tbl, meta_key, norm, size))
        elif read_offsets(conn)[meta_key] < 0 and mpath.exists():
            write_offset(conn, meta_key, size)

    if not pending:
        conn.commit()
        return False

    for tbl, meta_key, norm_recs, new_size in pending:
        if tbl == "runs":
            for rec in norm_recs:
                db.upsert_row(conn, "runs", db.RUN_COLS, rec)
        elif tbl == "cards":
            for rec in norm_recs:
                db.upsert_row(conn, "cards", db.CARD_COLS, rec)
                db.write_card_file(cards_dir, rec)
        else:
            for rec in norm_recs:
                db.upsert_row(conn, "edges", db.EDGE_COLS, rec)
        write_offset(conn, meta_key, new_size)
    conn.commit()
    return True


def ensure_ready_for_write_locked(root: Path) -> Path:
    db_path, runs_j, cards_j, edges_j, cards_dir, _ = schema.paths_for_root(root)
    if not db_path.exists():
        if has_nonempty_mirrors(root):
            raise ValueError(
                f"Lab DB missing at {db_path} while non-empty JSONL mirrors exist; "
                "run rebuild first"
            )
        root.mkdir(parents=True, exist_ok=True)
        cards_dir.mkdir(parents=True, exist_ok=True)
        with db.connect(db_path) as conn:
            conn.executescript(db.SCHEMA_SQL)
            for mirror in (runs_j, cards_j, edges_j):
                mirror.touch(exist_ok=True)
            write_all_offsets(root, conn)
            conn.commit()
        return db_path

    try:
        with db.connect(db_path) as conn:
            conn.execute(db.STORE_META_SQL)
            reconcile_locked(root, conn)
    except sqlite3.DatabaseError as exc:
        raise ValueError(f"Corrupt lab DB at {db_path}: {exc}") from exc
    return db_path


def prepare_read(root: Path) -> Path:
    db_path = schema.paths_for_root(root)[0]
    if not db_path.exists():
        hint = (
            "JSONL mirrors exist; run rebuild"
            if has_nonempty_mirrors(root)
            else "run init first"
        )
        raise ValueError(f"Lab DB missing at {db_path} ({hint})")

    needs_reconcile = False
    with db.store_lock(root, shared=True):
        try:
            with db.connect(db_path, wal=False) as conn:
                _check_tables(conn, db_path)
                states = _inspect_mirror_states(root, conn)
                offsets = read_offsets(conn)
                needs_reconcile = any(
                    size > applied or offsets[meta_key] < 0
                    for _, meta_key, _, applied, size in states
                )
        except sqlite3.DatabaseError as exc:
            raise ValueError(f"Corrupt lab DB at {db_path}: {exc}") from exc

    if needs_reconcile:
        with db.store_lock(root, shared=False):
            ensure_ready_for_write_locked(root)
    return db_path
