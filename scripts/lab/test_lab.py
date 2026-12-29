from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

try:
    from scripts.lab import db, ingest, query, retry, schema
except ImportError:
    import db
    import ingest
    import query
    import retry
    import schema

CLI_PATH = Path(__file__).resolve().parent / "recant_lab.py"
LIVE_E1_DIR = Path("/data/Dev/recant/sim-engine1-review-r2/artifacts")


def _run_cli(root: Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(CLI_PATH), "--root", str(root), *args],
        capture_output=True,
        text=True,
        check=False,
    )


class LabStoreTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_init_wal_pragmas_and_idempotency(self) -> None:
        first = db.init_store(self.root)
        second = db.init_store(self.root)
        self.assertEqual(first, second)
        db_path = Path(first["db_path"])
        self.assertTrue(db_path.exists())
        with db.connect(db_path) as conn:
            mode = conn.execute("PRAGMA journal_mode;").fetchone()[0]
            busy = conn.execute("PRAGMA busy_timeout;").fetchone()[0]
        self.assertEqual(str(mode).lower(), "wal")
        self.assertEqual(int(busy), 10000)

    def test_concurrent_wal_writes(self) -> None:
        db.init_store(self.root)
        errors: list[Exception] = []

        def worker(worker_id: int) -> None:
            try:
                for i in range(10):
                    db.log_run(
                        self.root,
                        {
                            "run_id": f"w{worker_id}-r{i}",
                            "engine": "engine1-pss",
                            "domain": "simulation",
                            "pdk": "gf180",
                            "corner": "TT",
                            "params": {"worker": worker_id, "step": i},
                            "metrics": {"speedup": 5.5 + i * 0.1},
                            "verdict": "PASS",
                        },
                    )
            except Exception as exc:
                errors.append(exc)

        threads = [threading.Thread(target=worker, args=(w,)) for w in range(6)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()

        self.assertEqual(errors, [])
        db_path, runs_jsonl, _, _, _ = schema.paths_for_root(self.root)
        with db.connect(db_path) as conn:
            count = conn.execute("SELECT COUNT(*) FROM runs").fetchone()[0]
        self.assertEqual(count, 60)
        jsonl_lines = [
            ln for ln in runs_jsonl.read_text(encoding="utf-8").splitlines() if ln
        ]
        self.assertEqual(len(jsonl_lines), 60)

    def test_dead_card_rejects_empty_reopen_condition(self) -> None:
        db.init_store(self.root)
        for bad in ("", "   "):
            with self.assertRaises(ValueError):
                db.log_card(
                    self.root,
                    {
                        "card_id": "DEAD-999",
                        "kind": "DEAD",
                        "domain": "thermal",
                        "title": "Bad clamp",
                        "summary": "Masked runaway",
                        "reopen_condition": bad,
                    },
                )
        proc = _run_cli(
            self.root,
            "log-card",
            "--card-id",
            "DEAD-998",
            "--kind",
            "DEAD",
            "--domain",
            "thermal",
            "--title",
            "Clamp",
            "--summary",
            "Fails",
            "--reopen-condition",
            "   ",
        )
        self.assertNotEqual(proc.returncode, 0)
        self.assertIn("reopen_condition", proc.stderr)
        self.assertFalse((self.root / "cards" / "DEAD-998.json").exists())

    def test_log_run_and_check_retry_catch_dead_ends_and_failed_hashes(self) -> None:
        db.log_run(
            self.root,
            {
                "run_id": "run-fail-1",
                "engine": "engine2",
                "domain": "magnetics",
                "params": {"core": "fair-rite-67", "gapped": False, "freq_mhz": 1.0},
                "metrics": {"q_1mhz": 75.4},
                "verdict": "FAIL",
                "notes": "Core loss dominated",
            },
        )
        db.log_card(
            self.root,
            {
                "card_id": "DEAD-001",
                "kind": "DEAD",
                "domain": "magnetics",
                "tags": ["fair-rite-67", "ungapped"],
                "title": "Ungapped Fair-Rite 67 RM6 coil at 1 MHz",
                "summary": "Q=75.4 core-loss limited",
                "root_cause": "Ungapped core loss",
                "reopen_condition": "Air-gapped or lower-loss ferrite only.",
                "evidence_ids": ["run-fail-1"],
            },
        )
        chk = retry.check_retry(
            self.root,
            domain="magnetics",
            params={"freq_mhz": 1.0, "gapped": False, "core": "fair-rite-67"},
            tags=["fair-rite-67"],
        )
        self.assertTrue(chk["blocked"])
        self.assertEqual(chk["failed_runs"][0]["run_id"], "run-fail-1")
        self.assertEqual(chk["dead_cards"][0]["card_id"], "DEAD-001")
        self.assertEqual(
            chk["dead_cards"][0]["reopen_condition"],
            "Air-gapped or lower-loss ferrite only.",
        )

        proc = _run_cli(
            self.root,
            "log-run",
            "--run-id",
            "run-retry-2",
            "--domain",
            "magnetics",
            "--verdict",
            "FAIL",
            "--params",
            '{"gapped": false, "core": "fair-rite-67", "freq_mhz": 1.0}',
            "--tags",
            "fair-rite-67",
        )
        self.assertEqual(proc.returncode, 0)
        self.assertIn("WARNING:", proc.stderr)
        self.assertIn("run-fail-1", proc.stderr)
        self.assertIn("DEAD-001", proc.stderr)
        self.assertIn("Air-gapped or lower-loss ferrite only.", proc.stderr)

        strict_hit = _run_cli(
            self.root,
            "check-retry",
            "--domain",
            "magnetics",
            "--tags",
            "fair-rite-67",
            "--strict",
        )
        self.assertEqual(strict_hit.returncode, 2)
        self.assertIn("DEAD-001", strict_hit.stdout)
        strict_ok = _run_cli(
            self.root,
            "check-retry",
            "--domain",
            "magnetics",
            "--params",
            '{"core": "3f4", "gapped": true}',
            "--strict",
        )
        self.assertEqual(strict_ok.returncode, 0)
        self.assertIn("CHECK-RETRY CLEAR", strict_ok.stdout)

    def test_query_brief_and_links_and_jsonl_rebuild(self) -> None:
        db.log_run(
            self.root,
            {
                "run_id": "run-win-1",
                "engine": "engine1-pss",
                "domain": "simulation",
                "pdk": "gf180",
                "corner": "TT",
                "params": {"copies": 125},
                "metrics": {"warm_speedup": 6.27, "core_err_pct": 0.006},
                "verdict": "PASS",
            },
        )
        db.log_card(
            self.root,
            {
                "card_id": "WIN-001",
                "kind": "WIN",
                "domain": "simulation",
                "tags": ["engine1", "pss"],
                "title": "Engine 1 50k speedup",
                "summary": "6.27x warm M5 speedup",
                "evidence_ids": ["run-win-1"],
                "consensus": "Triple-family",
            },
        )
        db.log_card(
            self.root,
            {
                "card_id": "DEAD-006",
                "kind": "DEAD",
                "domain": "simulation",
                "tags": ["lut", "8-row"],
                "title": "8-row cached LUT",
                "summary": "Misses multi-gate loss",
                "root_cause": "No charge sharing",
                "reopen_condition": "Never reopen; require unfolded ngspice.",
            },
        )
        db.link_records(
            self.root,
            {
                "src_id": "WIN-001",
                "dst_id": "run-win-1",
                "relation": "VERIFIED_BY",
                "notes": "Live test",
            },
        )
        proc = _run_cli(
            self.root,
            "query",
            "--domain",
            "simulation",
            "--format",
            "brief",
        )
        self.assertEqual(proc.returncode, 0)
        self.assertIn("RECANT-LAB PRE-FLIGHT BRIEF", proc.stdout)
        self.assertIn("DO NOT RETRY (DEAD):", proc.stdout)
        self.assertIn("DEAD-006", proc.stdout)
        self.assertIn("WIN-001", proc.stdout)
        self.assertIn("run-win-1", proc.stdout)

        before = query.query_store(self.root, limit=100)
        rebuilt = db.rebuild_db(self.root)
        after = query.query_store(self.root, limit=100)
        self.assertEqual(rebuilt["runs"], 1)
        self.assertEqual(rebuilt["cards"], 2)
        self.assertEqual(rebuilt["edges"], 1)
        self.assertEqual(before["counts"], after["counts"])
        self.assertEqual(
            [c["card_id"] for c in before["cards"]],
            [c["card_id"] for c in after["cards"]],
        )

    def test_idempotent_engine1_artifact_ingestion(self) -> None:
        src_root = self.root / "src"
        art_dir = src_root / "sim-engine1-review-r2" / "artifacts"
        art_dir.mkdir(parents=True, exist_ok=True)
        real_meas = LIVE_E1_DIR / "round2_measurements.json"
        if real_meas.exists():
            for name in (
                "round2_measurements.json",
                "round2_asap7.json",
                "round2_fredkin.json",
            ):
                src_file = LIVE_E1_DIR / name
                if src_file.exists():
                    (art_dir / name).write_bytes(src_file.read_bytes())
            min_expected = 15
        else:
            (art_dir / "round2_measurements.json").write_text(
                json.dumps(
                    {
                        "commit": "a0c67a35",
                        "machines": {"grouped_50k": "Apple M5", "linux": "Linux"},
                        "grouped_50k": {
                            "process": "gf180",
                            "circuit": "R4LAL-2W Fredkin",
                            "physical_mos": 50000,
                            "copies": 125,
                            "warm_speedup": 6.27,
                            "core_err_pct": 0.006,
                            "fast_bit_errors": 0,
                        },
                        "linux": {"verify": []},
                        "mac_verify": [],
                        "sensitivity": {},
                    }
                ),
                encoding="utf-8",
            )
            min_expected = 1

        store_root = self.root / "store"
        first = ingest.ingest_program(store_root, source_root=src_root)
        self.assertGreaterEqual(first["engine1_runs"], min_expected)
        self.assertEqual(first["runs_changed"], first["runs_scanned"])
        self.assertEqual(first["cards_total"], 17)
        self.assertEqual(first["cards_changed"], 17)

        runs_jsonl = schema.paths_for_root(store_root)[1]
        lines_after_first = len(runs_jsonl.read_text(encoding="utf-8").splitlines())
        second = ingest.ingest_program(store_root, source_root=src_root)
        self.assertEqual(second["runs_changed"], 0)
        self.assertEqual(second["cards_changed"], 0)
        self.assertEqual(second["edges_changed"], 0)
        lines_after_second = len(runs_jsonl.read_text(encoding="utf-8").splitlines())
        self.assertEqual(lines_after_first, lines_after_second)


if __name__ == "__main__":
    unittest.main()
