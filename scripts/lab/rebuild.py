from __future__ import annotations

import json
import os
import sqlite3
import tempfile
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, schema
except ImportError:
    import db
    import schema


def _strict_read_jsonl(path: Path) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    with open(path, encoding="utf-8") as fh:
        for lineno, raw_line in enumerate(fh, 1):
            stripped = raw_line.strip()
            if not stripped:
                continue
            try:
                obj = json.loads(stripped)
            except json.JSONDecodeError as exc:
                raise ValueError(
                    f"{path.name}:{lineno}: malformed JSONL line: {exc}"
                ) from exc
            if not isinstance(obj, dict):
                raise ValueError(
                    f"{path.name}:{lineno}: expected JSON object, got {type(obj).__name__}"
                )
            rows.append(obj)
    return rows


def _db_has_data(db_path: Path) -> bool:
    if not db_path.exists():
        return False
    try:
        with db.connect(db_path, wal=False) as conn:
            for tbl in ("runs", "cards", "edges"):
                row = conn.execute(
                    "SELECT name FROM sqlite_master WHERE type='table' AND name=?",
                    (tbl,),
                ).fetchone()
                if (
                    row
                    and conn.execute(f"SELECT COUNT(*) FROM {tbl}").fetchone()[0] > 0
                ):
                    return True
    except sqlite3.DatabaseError:
        return True
    return False


def rebuild_db(root: Path, *, allow_missing: bool = False) -> dict[str, int]:
    with db.store_lock(root):
        db_path, runs_jsonl, cards_jsonl, edges_jsonl, cards_dir, _ = (
            schema.paths_for_root(root)
        )
        root.mkdir(parents=True, exist_ok=True)
        missing = [
            p.name for p in (runs_jsonl, cards_jsonl, edges_jsonl) if not p.exists()
        ]
        if missing and not allow_missing:
            if _db_has_data(db_path) or len(missing) == 3:
                raise ValueError(
                    f"Missing required JSONL mirror(s) {missing}; "
                    "pass --allow-missing to override"
                )
        runs_recs = (
            [schema.normalize_run(r) for r in _strict_read_jsonl(runs_jsonl)]
            if runs_jsonl.exists()
            else []
        )
        cards_recs = (
            [schema.normalize_card(c) for c in _strict_read_jsonl(cards_jsonl)]
            if cards_jsonl.exists()
            else []
        )
        edges_recs = (
            [schema.normalize_edge(e) for e in _strict_read_jsonl(edges_jsonl)]
            if edges_jsonl.exists()
            else []
        )
        seen_cards = {c["card_id"] for c in cards_recs}
        if not cards_jsonl.exists() and cards_dir.exists():
            for card_file in sorted(cards_dir.glob("*.json")):
                with open(card_file, encoding="utf-8") as fh:
                    rec = schema.normalize_card(json.load(fh))
                if rec["card_id"] not in seen_cards:
                    cards_recs.append(rec)
                    seen_cards.add(rec["card_id"])

        fd, tmp_name = tempfile.mkstemp(
            prefix=f"lab.db.tmp.{os.getpid()}.", dir=str(root)
        )
        os.close(fd)
        tmp_path = Path(tmp_name)
        try:
            with db.connect(tmp_path, wal=False) as conn:
                conn.executescript(db.SCHEMA_SQL)
                for rec in runs_recs:
                    db.upsert_row(conn, "runs", db.RUN_COLS, rec)
                for rec in cards_recs:
                    db.upsert_row(conn, "cards", db.CARD_COLS, rec)
                for rec in edges_recs:
                    db.upsert_row(conn, "edges", db.EDGE_COLS, rec)
                conn.commit()
                check = conn.execute("PRAGMA integrity_check;").fetchone()[0]
                if str(check).lower() != "ok":
                    raise ValueError(f"Rebuilt DB failed integrity_check: {check}")
                final_cards = [
                    dict(r)
                    for r in conn.execute(
                        "SELECT * FROM cards ORDER BY card_id"
                    ).fetchall()
                ]
                counts = {
                    "replayed_runs": len(runs_recs),
                    "replayed_cards": len(cards_recs),
                    "replayed_edges": len(edges_recs),
                    "runs": conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0],
                    "cards": len(final_cards),
                    "edges": conn.execute("SELECT COUNT(*) FROM edges").fetchone()[0],
                }
            with open(tmp_path, "rb") as fh:
                os.fsync(fh.fileno())
            os.replace(tmp_path, db_path)
            for suffix in ("-wal", "-shm"):
                sidecar = Path(f"{db_path}{suffix}")
                if sidecar.exists():
                    sidecar.unlink()
            with db.connect(db_path, wal=True) as conn:
                conn.execute("PRAGMA quick_check;").fetchone()
            cards_dir.mkdir(parents=True, exist_ok=True)
            live_card_ids = {c["card_id"] for c in final_cards}
            for card in final_cards:
                db.write_card_file(cards_dir, card)
            for existing_file in sorted(cards_dir.glob("*.json")):
                if existing_file.stem not in live_card_ids:
                    existing_file.unlink()
            return counts
        except Exception:
            for suffix in ("", "-wal", "-shm"):
                p = Path(f"{tmp_path}{suffix}")
                if p.exists():
                    p.unlink()
            raise
