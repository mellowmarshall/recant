from __future__ import annotations

import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

try:
    from scripts.lab import db, query, rebuild, retry, schema
except ImportError:
    import db
    import query
    import rebuild
    import retry
    import schema

CLI_PATH = Path(__file__).resolve().parent / "recant_lab.py"


def _run_cli(root: Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(CLI_PATH), "--root", str(root), *args],
        capture_output=True,
        text=True,
        check=False,
    )


class LabDurabilityAndGuardTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self) -> None:
        cards_dir = self.root / "cards"
        if cards_dir.exists():
            os.chmod(cards_dir, 0o755)
        self._tmp.cleanup()

    def test_fail_closed_on_missing_or_corrupt_db_and_mirrors(self) -> None:
        missing_root = self.root / "nonexistent"
        for cmd in (
            ("check-retry", "--domain", "magnetics", "--tags", "fair-rite-67"),
            ("query", "--format", "brief"),
        ):
            proc = _run_cli(missing_root, *cmd)
            self.assertNotEqual(proc.returncode, 0)
            self.assertFalse(missing_root.exists())

        db.init_store(self.root)
        empty_proc = _run_cli(self.root, "query", "--format", "brief")
        self.assertEqual(empty_proc.returncode, 0)
        self.assertIn("0 DEAD, 0 WIN, 0 HYP", empty_proc.stdout)

        db.log_run(
            self.root,
            {
                "run_id": "keep-1",
                "domain": "simulation",
                "params": {"copies": 10},
                "verdict": "PASS",
            },
        )
        db_path, runs_jsonl, _, _, _, _ = schema.paths_for_root(self.root)
        saved_db = db_path.read_bytes()
        for suffix in ("", "-wal", "-shm"):
            p = Path(f"{db_path}{suffix}")
            if p.exists():
                p.unlink()
        self.assertNotEqual(_run_cli(self.root, "init").returncode, 0)
        self.assertNotEqual(
            _run_cli(
                self.root,
                "log-run",
                "--run-id",
                "x",
                "--domain",
                "simulation",
                "--verdict",
                "PASS",
            ).returncode,
            0,
        )
        self.assertFalse(db_path.exists())

        db_path.write_bytes(saved_db)
        rebuild.rebuild_db(self.root)
        runs_jsonl.unlink()
        self.assertNotEqual(_run_cli(self.root, "init").returncode, 0)
        self.assertNotEqual(_run_cli(self.root, "query").returncode, 0)
        self.assertNotEqual(_run_cli(self.root, "rebuild").returncode, 0)

    def test_cold_start_multiprocess_cli_concurrency(self) -> None:
        cold_root = self.root / "cold"

        def spawn_one(idx: int) -> subprocess.CompletedProcess[str]:
            return _run_cli(
                cold_root,
                "log-run",
                "--run-id",
                f"mp-run-{idx}",
                "--domain",
                "simulation",
                "--verdict",
                "PASS",
                "--params",
                json.dumps({"step": idx, "copies": 32}),
            )

        with ThreadPoolExecutor(max_workers=12) as pool:
            results = list(pool.map(spawn_one, range(24)))

        failed = [(r.returncode, r.stderr) for r in results if r.returncode != 0]
        self.assertEqual(failed, [])
        db_path, runs_jsonl, _, _, _, _ = schema.paths_for_root(cold_root)
        with db.connect(db_path) as conn:
            self.assertEqual(
                conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 24
            )
        lines = [ln for ln in runs_jsonl.read_text(encoding="utf-8").splitlines() if ln]
        self.assertEqual(len(lines), 24)

    def test_unapplied_jsonl_tail_auto_reconciles_on_check_retry_and_log_run(
        self,
    ) -> None:
        db.init_store(self.root)
        db_path, runs_jsonl, _, _, _, _ = schema.paths_for_root(self.root)
        crashed_fail = schema.normalize_run(
            {
                "run_id": "crashed-fail-1",
                "domain": "magnetics",
                "params": {"core": "3f4", "turns": 42},
                "verdict": "FAIL",
                "notes": "Simulated crash after JSONL fsync",
            }
        )
        db.append_jsonl_durable(runs_jsonl, crashed_fail)
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 0)
        chk = retry.check_retry(
            self.root, domain="magnetics", params={"core": "3f4", "turns": 42}
        )
        self.assertTrue(chk["blocked"])
        self.assertEqual(chk["failed_runs"][0]["run_id"], "crashed-fail-1")

        crashed_second = schema.normalize_run(
            {
                "run_id": "crashed-pass-2",
                "domain": "magnetics",
                "params": {"core": "3f4", "turns": 43},
                "verdict": "PASS",
            }
        )
        db.append_jsonl_durable(runs_jsonl, crashed_second)
        db.log_run(
            self.root,
            {
                "run_id": "after-crash-3",
                "domain": "magnetics",
                "params": {"core": "3f4", "turns": 44},
                "verdict": "PASS",
            },
        )
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 3)

    def test_rebuild_corrupt_tail_shrink_guard_and_blocked_cards_dir(self) -> None:
        db.log_run(
            self.root,
            {
                "run_id": "keep-run-1",
                "domain": "simulation",
                "params": {"copies": 10},
                "verdict": "PASS",
            },
        )
        db.log_card(
            self.root,
            {
                "card_id": "DEAD-010",
                "kind": "DEAD",
                "domain": "thermal",
                "tags": ["clamp", "runaway"],
                "title": "Clamp failure",
                "summary": "Bad clamp",
                "reopen_condition": "Never reopen clamping; fail closed at T_RUNAWAY.",
            },
        )
        db_path, runs_jsonl, _, _, cards_dir, _ = schema.paths_for_root(self.root)
        orig_runs = runs_jsonl.read_bytes()

        runs_jsonl.write_bytes(b"")
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(self.root)
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(self.root, allow_missing=True)
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 1)

        corrupt_root = self.root / "corrupt_rebuild"
        corrupt_root.mkdir()
        c_db, c_runs, c_cards, c_edges, _, _ = schema.paths_for_root(corrupt_root)
        c_db.write_bytes(b"corrupt-db")
        c_runs.write_bytes(b"")
        c_cards.write_bytes(b"")
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(corrupt_root)
        c_edges.write_bytes(b"")
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(corrupt_root)
        self.assertEqual(rebuild.rebuild_db(corrupt_root, allow_shrink=True)["runs"], 0)

        runs_jsonl.write_bytes(orig_runs + b'{"run_id": "truncated')
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(self.root)
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 1)

        runs_jsonl.write_bytes(orig_runs)
        db_inode_before = db_path.stat().st_ino
        os.chmod(cards_dir, stat.S_IRUSR | stat.S_IXUSR)
        try:
            with self.assertRaises((PermissionError, OSError)):
                rebuild.rebuild_db(self.root)
            self.assertEqual(db_path.stat().st_ino, db_inode_before)
        finally:
            os.chmod(cards_dir, 0o755)

        counts = rebuild.rebuild_db(self.root)
        self.assertEqual(counts["runs"], 1)
        self.assertEqual(counts["cards"], 1)

    def test_preserve_omitted_fields_and_block_all_weakening_without_force(
        self,
    ) -> None:
        db.init_store(self.root)
        for bad_rc in (None, False, 0, [], {}, "", "   ", ".", "n/a", "\u200b", "tiny"):
            with self.assertRaises(ValueError):
                db.log_card(
                    self.root,
                    {
                        "card_id": "DEAD-BAD",
                        "kind": "DEAD",
                        "domain": "thermal",
                        "title": "Bad",
                        "summary": "Bad",
                        "reopen_condition": bad_rc,
                    },
                )
        for bad_id in ("../escape", "a/b", "..", "bad card"):
            with self.assertRaises(ValueError):
                db.log_card(
                    self.root,
                    {
                        "card_id": bad_id,
                        "kind": "HYP",
                        "domain": "thermal",
                        "title": "Bad id",
                        "summary": "Bad id",
                    },
                )

        db.log_card(
            self.root,
            {
                "card_id": "DEAD-007",
                "kind": "DEAD",
                "domain": "virtual-lab",
                "tags": ["edge-launch", "slow-ramp"],
                "title": "Slow edge ramp",
                "summary": "Fails lock",
                "measured": {
                    "match_rules": [
                        {
                            "name": "slow_edge",
                            "all": [
                                {"field": ["launch", "launch_mode"], "eq": "edge"},
                                {"field": ["ramp_s"], "gte": 1e-6},
                            ],
                        }
                    ]
                },
                "reopen_condition": "Verified phase park plus driven star circuit.",
                "evidence_ids": ["e4-bulk1uf-edge-1000ns-tt"],
            },
        )
        proc = _run_cli(
            self.root,
            "log-card",
            "--card-id",
            "DEAD-007",
            "--title",
            "Slow edge ramp updated title",
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        chk = retry.check_retry(
            self.root,
            domain="virtual-lab",
            params={"launch_mode": "edge", "ramp_s": 1e-6},
        )
        self.assertTrue(chk["blocked"])
        updated = query.query_store(self.root, domain="virtual-lab")["cards"][0]
        self.assertEqual(updated["tags"], ["edge-launch", "slow-ramp"])
        self.assertEqual(updated["evidence_ids"], ["e4-bulk1uf-edge-1000ns-tt"])

        for bad_update in (
            {"card_id": "DEAD-007", "kind": "HYP"},
            {"card_id": "DEAD-007", "domain": "other-domain"},
            {"card_id": "DEAD-007", "tags": ["edge-launch"]},
            {"card_id": "DEAD-007", "measured": {}},
        ):
            with self.assertRaises(ValueError, msg=f"allowed {bad_update}"):
                db.log_card(self.root, bad_update)

        db.log_run(
            self.root,
            {
                "run_id": "run-fail-guard",
                "domain": "virtual-lab",
                "params": {"launch": "edge", "ramp_s": 1e-6},
                "verdict": "FAIL",
            },
        )
        for bad_verdict in ("PASS", "INDEXED", "CONDITIONAL"):
            with self.assertRaises(ValueError, msg=f"allowed FAIL->{bad_verdict}"):
                db.log_run(
                    self.root,
                    {
                        "run_id": "run-fail-guard",
                        "domain": "virtual-lab",
                        "params": {"launch": "edge", "ramp_s": 1e-6},
                        "verdict": bad_verdict,
                    },
                )
        with self.assertRaises(ValueError):
            db.log_run(
                self.root,
                {
                    "run_id": "run-fail-guard",
                    "domain": "virtual-lab",
                    "params": {"launch": "oneshot", "ramp_s": 1e-6},
                    "verdict": "FAIL",
                },
            )
        forced = db.log_run(
            self.root,
            {
                "run_id": "run-fail-guard",
                "domain": "virtual-lab",
                "params": {"launch": "edge", "ramp_s": 1e-6},
                "verdict": "PASS",
            },
            force=True,
            reopen_reason="Verified pre-launch phase park solved slow ramp",
        )
        self.assertEqual(forced["run"]["verdict"], "PASS")


if __name__ == "__main__":
    unittest.main()
