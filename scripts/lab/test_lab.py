from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

try:
    from scripts.lab import db, query, rebuild, schema
except ImportError:
    import db
    import query
    import rebuild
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
        self._tmp.cleanup()

    def test_fail_closed_on_missing_or_corrupt_db(self) -> None:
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

        db_path = schema.paths_for_root(self.root)[0]
        db_path.write_bytes(b"corrupt-not-sqlite")
        for cmd in (
            ("check-retry", "--domain", "magnetics"),
            ("query", "--format", "brief"),
        ):
            proc = _run_cli(self.root, *cmd)
            self.assertNotEqual(proc.returncode, 0)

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

    def test_rebuild_atomic_preserves_live_db_on_corrupt_tail_or_missing_mirror(
        self,
    ) -> None:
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
        db_path, runs_jsonl, cards_jsonl, edges_jsonl, cards_dir, _ = (
            schema.paths_for_root(self.root)
        )
        orig_bytes = runs_jsonl.read_bytes()
        with open(runs_jsonl, "ab") as fh:
            fh.write(b'{"run_id": "truncated-tail')
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(self.root)
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 1)
            self.assertEqual(
                conn.execute("SELECT COUNT(*) FROM cards").fetchone()[0], 1
            )

        runs_jsonl.write_bytes(orig_bytes)
        edges_jsonl.unlink()
        with self.assertRaises(ValueError):
            rebuild.rebuild_db(self.root)
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 1)

        stale = cards_dir / "STALE-999.json"
        stale.write_text("{}", encoding="utf-8")
        (cards_dir / "DEAD-010.json").unlink()
        counts = rebuild.rebuild_db(self.root, allow_missing=True)
        self.assertEqual(counts["runs"], 1)
        self.assertEqual(counts["cards"], 1)
        self.assertTrue((cards_dir / "DEAD-010.json").exists())
        self.assertFalse(stale.exists())

    def test_crash_between_jsonl_append_and_sqlite_commit_recovers_via_rebuild(
        self,
    ) -> None:
        db.init_store(self.root)
        db_path, runs_jsonl, _, _, _, _ = schema.paths_for_root(self.root)
        crashed_rec = schema.normalize_run(
            {
                "run_id": "crash-recovered-1",
                "domain": "magnetics",
                "params": {"core": "3f4", "gapped": True},
                "verdict": "PASS",
            }
        )
        db.append_jsonl_durable(runs_jsonl, crashed_rec)
        with db.connect(db_path) as conn:
            self.assertEqual(conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0], 0)
        counts = rebuild.rebuild_db(self.root)
        self.assertEqual(counts["runs"], 1)
        res = query.query_store(self.root, domain="magnetics")
        self.assertEqual(res["runs"][0]["run_id"], "crash-recovered-1")

    def test_dead_card_validation_path_traversal_and_downgrade_guards(self) -> None:
        db.init_store(self.root)
        for bad_rc in (
            None,
            False,
            0,
            [],
            {},
            "",
            "   ",
            ".",
            "n/a",
            "\u200b\u200c\ufeff",
            "short",
        ):
            with self.assertRaises(ValueError, msg=f"accepted {bad_rc!r}"):
                db.log_card(
                    self.root,
                    {
                        "card_id": "DEAD-BAD",
                        "kind": "DEAD",
                        "domain": "thermal",
                        "title": "Bad card",
                        "summary": "Invalid reopen",
                        "reopen_condition": bad_rc,
                    },
                )

        for bad_id in ("../escape", "a/b", "..", "bad card"):
            with self.assertRaises(ValueError, msg=f"accepted {bad_id!r}"):
                db.log_card(
                    self.root,
                    {
                        "card_id": bad_id,
                        "kind": "HYP",
                        "domain": "thermal",
                        "title": "Bad id",
                        "summary": "Should fail",
                    },
                )

        db.log_card(
            self.root,
            {
                "card_id": "DEAD-050",
                "kind": "DEAD",
                "domain": "thermal",
                "tags": ["thermal-fem", "220c"],
                "title": "Clamp",
                "summary": "Masked runaway",
                "reopen_condition": "Never reopen clamp; fail closed at T_RUNAWAY.",
            },
        )
        proc_no_tags = _run_cli(
            self.root,
            "log-card",
            "--card-id",
            "DEAD-050",
            "--kind",
            "DEAD",
            "--domain",
            "thermal",
            "--title",
            "Clamp updated",
            "--summary",
            "Still masked runaway",
            "--reopen-condition",
            "Never reopen clamp; fail closed at T_RUNAWAY.",
        )
        self.assertEqual(proc_no_tags.returncode, 0)
        card = query.query_store(self.root, domain="thermal")["cards"][0]
        self.assertEqual(card["tags"], ["thermal-fem", "220c"])

        with self.assertRaises(ValueError):
            db.log_card(
                self.root,
                {
                    "card_id": "DEAD-050",
                    "kind": "HYP",
                    "domain": "thermal",
                    "title": "Downgraded",
                    "summary": "Attempted silent downgrade",
                },
            )
        forced = db.log_card(
            self.root,
            {
                "card_id": "DEAD-050",
                "kind": "HYP",
                "domain": "thermal",
                "title": "Reopened with proof",
                "summary": "Verified new physics",
            },
            force=True,
            reopen_reason="Independent proof replaced clamp with exact Jacobian solver",
        )
        self.assertEqual(forced["card"]["kind"], "HYP")

        db.log_run(
            self.root,
            {
                "run_id": "run-guard-1",
                "domain": "virtual-lab",
                "params": {"launch": "edge", "ramp_s": 1e-6},
                "verdict": "FAIL",
            },
        )
        with self.assertRaises(ValueError):
            db.log_run(
                self.root,
                {
                    "run_id": "run-guard-1",
                    "domain": "virtual-lab",
                    "params": {"launch": "edge", "ramp_s": 1e-6},
                    "verdict": "PASS",
                },
            )
        flipped = db.log_run(
            self.root,
            {
                "run_id": "run-guard-1",
                "domain": "virtual-lab",
                "params": {"launch": "edge", "ramp_s": 1e-6},
                "verdict": "PASS",
            },
            force=True,
            reopen_reason="Re-run passed with verified phase park circuit",
        )
        self.assertEqual(flipped["run"]["verdict"], "PASS")
        self.assertIn("[reopened:", flipped["run"]["notes"])

    def test_torn_jsonl_trailing_newline_guard(self) -> None:
        db.init_store(self.root)
        runs_jsonl = schema.paths_for_root(self.root)[1]
        runs_jsonl.write_bytes(b'{"partial":true}')
        db.log_run(
            self.root,
            {
                "run_id": "after-torn-1",
                "domain": "simulation",
                "params": {"copies": 1},
                "verdict": "PASS",
            },
        )
        lines = runs_jsonl.read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(lines), 2)
        self.assertEqual(json.loads(lines[1])["run_id"], "after-torn-1")


if __name__ == "__main__":
    unittest.main()
