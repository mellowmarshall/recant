from __future__ import annotations

import json
import os
import sqlite3
import tempfile
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, schema, store_sync
except ImportError:
    import db
    import schema
    import store_sync


def _strict_read_jsonl(path: Path) -> list[dict[str, Any]]:
    raw = path.read_bytes()
    if raw and not raw.endswith(b"\n"):
        raise ValueError(
            f"{path.name}: file does not end with newline (possible truncated tail)"
        )
    rows: list[dict[str, Any]] = []
    for lineno, raw_line in enumerate(raw.decode("utf-8").splitlines(), 1):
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


def _live_counts(db_path: Path) -> tuple[str, dict[str, int]]:
    empty = {"runs": 0, "cards": 0, "edges": 0}
    if not db_path.exists():
        return "missing", empty
    try:
        with db.connect(db_path, wal=False) as conn:
            counts: dict[str, int] = {}
            for tbl in ("runs", "cards", "edges"):
                row = conn.execute(
                    "SELECT name FROM sqlite_master WHERE type='table' AND name=?",
                    (tbl,),
                ).fetchone()
                counts[tbl] = (
                    int(conn.execute(f"SELECT COUNT(*) FROM {tbl}").fetchone()[0])
                    if row
                    else 0
                )
            return "ok", counts
    except sqlite3.DatabaseError:
        return "corrupt", empty


def _stage_cards(
    cards_dir: Path, cards: list[dict[str, Any]]
) -> list[tuple[Path, Path]]:
    cards_dir.mkdir(parents=True, exist_ok=True)
    if not os.access(cards_dir, os.W_OK | os.X_OK):
        raise PermissionError(f"Cards directory not writable: {cards_dir}")
    staged: list[tuple[Path, Path]] = []
    try:
        for card in cards:
            schema.validate_card_id(card["card_id"])
            fd, tmp_name = tempfile.mkstemp(
                prefix=f".{card['card_id']}.{os.getpid()}.stage.",
                suffix=".tmp",
                dir=str(cards_dir),
            )
            with os.fdopen(fd, "w", encoding="utf-8") as fh:
                json.dump(db.card_pretty_payload(card), fh, indent=2, sort_keys=True)
                fh.write("\n")
                fh.flush()
                os.fsync(fh.fileno())
            staged.append((Path(tmp_name), cards_dir / f"{card['card_id']}.json"))
        if not cards:
            fd, probe = tempfile.mkstemp(
                prefix=f".probe.{os.getpid()}.", suffix=".tmp", dir=str(cards_dir)
            )
            os.close(fd)
            os.unlink(probe)
    except Exception:
        for tmp_file, _ in staged:
            if tmp_file.exists():
                tmp_file.unlink()
        raise
    return staged


def rebuild_db(
    root: Path,
    *,
    allow_missing: bool = False,
    allow_shrink: bool = False,
) -> dict[str, int]:
    with db.store_lock(root):
        db_path, runs_jsonl, cards_jsonl, edges_jsonl, cards_dir, _ = (
            schema.paths_for_root(root)
        )
        root.mkdir(parents=True, exist_ok=True)
        db_status, live_counts = _live_counts(db_path)
        missing = [
            p.name for p in (runs_jsonl, cards_jsonl, edges_jsonl) if not p.exists()
        ]
        if missing and not allow_missing:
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

        rebuilt_unique = {
            "runs": len({r["run_id"] for r in runs_recs}),
            "cards": len({c["card_id"] for c in cards_recs}),
            "edges": len(
                {(e["src_id"], e["dst_id"], e["relation"]) for e in edges_recs}
            ),
        }
        if not allow_shrink:
            if db_status == "corrupt" and sum(rebuilt_unique.values()) == 0:
                raise ValueError(
                    "Refusing to replace corrupt lab.db with empty mirrors; "
                    "pass --allow-shrink to override"
                )
            shrunk = [
                f"{tbl} {live_counts[tbl]}->{rebuilt_unique[tbl]}"
                for tbl in ("runs", "cards", "edges")
                if rebuilt_unique[tbl] < live_counts[tbl]
            ]
            if shrunk:
                raise ValueError(
                    f"Refusing to shrink live store ({', '.join(shrunk)}); "
                    "pass --allow-shrink to override"
                )

        fd, tmp_name = tempfile.mkstemp(
            prefix=f"lab.db.tmp.{os.getpid()}.", dir=str(root)
        )
        os.close(fd)
        tmp_path = Path(tmp_name)
        staged_cards: list[tuple[Path, Path]] = []
        try:
            with db.connect(tmp_path, wal=False) as conn:
                conn.executescript(db.SCHEMA_SQL)
                for rec in runs_recs:
                    db.upsert_row(conn, "runs", db.RUN_COLS, rec)
                for rec in cards_recs:
                    db.upsert_row(conn, "cards", db.CARD_COLS, rec)
                for rec in edges_recs:
                    db.upsert_row(conn, "edges", db.EDGE_COLS, rec)
                store_sync.write_all_offsets(root, conn)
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
            staged_cards = _stage_cards(cards_dir, final_cards)
            for mirror in (runs_jsonl, cards_jsonl, edges_jsonl):
                if not mirror.exists():
                    mirror.touch()
            os.replace(tmp_path, db_path)
            for suffix in ("-wal", "-shm"):
                sidecar = Path(f"{db_path}{suffix}")
                if sidecar.exists():
                    sidecar.unlink()
            with db.connect(db_path, wal=True) as conn:
                conn.execute("PRAGMA quick_check;").fetchone()
            live_card_ids = {c["card_id"] for c in final_cards}
            for tmp_file, target_file in staged_cards:
                os.replace(tmp_file, target_file)
            for existing_file in sorted(cards_dir.glob("*.json")):
                if existing_file.stem not in live_card_ids:
                    existing_file.unlink()
            return counts
        except Exception:
            for tmp_file, _ in staged_cards:
                if tmp_file.exists():
                    tmp_file.unlink()
            for suffix in ("", "-wal", "-shm"):
                p = Path(f"{tmp_path}{suffix}")
                if p.exists():
                    p.unlink()
            raise
