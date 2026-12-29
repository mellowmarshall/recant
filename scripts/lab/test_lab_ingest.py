from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

try:
    from scripts.lab import db, ingest, ingest_engines, query, retry, schema
except ImportError:
    import db
    import ingest
    import ingest_engines
    import query
    import retry
    import schema

LIVE_ROOT = Path("/data/Dev/recant")
LIVE_E4_RUNS = LIVE_ROOT / "sim-engine4-virtual-lab" / "runs"


class LabIngestAndRetryTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_physical_params_hash_normalization(self) -> None:
        p1 = {
            "Rows": 32.0,
            "freq_hz": 1e6,
            "coil": " rm8 ",
            "tag": "run_A",
            "rel_case": "dir/a",
            "run_tag": "ignored",
            "timestamp": "2026-01-01",
        }
        p2 = {
            "rows": 32,
            "FREQ_HZ": 1000000,
            "coil": "rm8",
            "tag": "run_B",
            "path": "/tmp/other",
            "run_id": "different",
        }
        self.assertEqual(schema.compute_params_hash(p1), schema.compute_params_hash(p2))
        rec = schema.normalize_run(
            {
                "run_id": "r1",
                "domain": "virtual-lab",
                "params": p1,
                "params_hash": "spoofed-hash",
                "verdict": "PASS",
            }
        )
        self.assertEqual(rec["params_hash"], schema.compute_params_hash(p2))
        self.assertNotIn("rel_case", json.loads(rec["params_json"]))

    def test_verdict_parsing_and_empty_engine3_zero_fabrication(self) -> None:
        src = self.root / "src"
        (src / "sim-engine3-spice-check").mkdir(parents=True)
        e3_runs, e3_metrics = ingest_engines.collect_engine3_runs(src)
        self.assertEqual(e3_runs, [])
        self.assertEqual(e3_metrics, {})

        t6 = src / "track6-mac-2d-pex"
        t6.mkdir(parents=True)
        (t6 / "mac_2d_pex_results.json").write_text(
            json.dumps({"auto": [{"tag": "a", "ok": True}, {"tag": "b", "ok": False}]}),
            encoding="utf-8",
        )
        (t6 / "plain_dump.json").write_text(
            json.dumps({"area_um2": 9413.1, "bbox_um": [100, 90]}),
            encoding="utf-8",
        )
        (t6 / "bad.json").write_text("{broken json", encoding="utf-8")

        t9 = src / "track9a-test"
        t9.mkdir(parents=True)
        (t9 / "REPORT.md").write_text(
            "# Track 9A\n\n## Executive Verdict (GO / NO-GO)\n\nThreshold details.\n",
            encoding="utf-8",
        )
        m4 = src / "moonshot4-test"
        m4.mkdir(parents=True)
        (m4 / "REPORT.md").write_text(
            "# Moonshot 4\n\n## Conclusion\n\n**PASS (Verified End-to-End).**\n",
            encoding="utf-8",
        )
        t1 = src / "track1-reversible-discovery" / "routeb"
        t1.mkdir(parents=True)
        (t1 / "oracle.json").write_text(
            json.dumps({"status": "PASS", "verified": True}),
            encoding="utf-8",
        )

        store = self.root / "store"
        summary = ingest.ingest_program(store, source_root=src, include_cards=False)
        self.assertEqual(summary["skipped_unparseable_json"], 1)
        by_id = {
            r["run_id"]: r["verdict"]
            for r in query.query_store(store, limit=100)["runs"]
        }
        self.assertEqual(by_id["artifact-track6-mac-2d-pex-mac-2d-pex-results"], "FAIL")
        self.assertEqual(by_id["artifact-track6-mac-2d-pex-plain-dump"], "INDEXED")
        self.assertEqual(by_id["report-track9a-test"], "INDEXED")
        self.assertEqual(by_id["report-moonshot4-test"], "PASS")
        self.assertEqual(
            by_id["artifact-track1-reversible-discovery-routeb-oracle"], "PASS"
        )

    def test_manual_edit_preserved_on_reingest_unless_overwritten(self) -> None:
        src = self.root / "src"
        src.mkdir()
        store = self.root / "store"
        first = ingest.ingest_program(store, source_root=src)
        self.assertEqual(first["cards_changed"], 17)

        db.log_card(
            store,
            {
                "card_id": "WIN-001",
                "kind": "WIN",
                "domain": "simulation",
                "tags": ["custom-tag"],
                "title": "Manual custom title",
                "summary": "Manual custom summary",
            },
        )
        second = ingest.ingest_program(store, source_root=src)
        self.assertEqual(second["cards_changed"], 0)
        self.assertEqual(second["cards_preserved"], 17)
        win1 = [
            c
            for c in query.query_store(store, kind="WIN")["cards"]
            if c["card_id"] == "WIN-001"
        ][0]
        self.assertEqual(win1["title"], "Manual custom title")
        self.assertEqual(win1["tags"], ["custom-tag"])

        third = ingest.ingest_program(store, source_root=src, overwrite_manual=True)
        self.assertEqual(third["cards_changed"], 1)
        win1_after = [
            c
            for c in query.query_store(store, kind="WIN")["cards"]
            if c["card_id"] == "WIN-001"
        ][0]
        self.assertNotEqual(win1_after["title"], "Manual custom title")

    def test_retry_positive_and_negative_controls(self) -> None:
        store = self.root / "store"
        src = LIVE_ROOT if LIVE_E4_RUNS.is_dir() else (self.root / "empty_src")
        src.mkdir(exist_ok=True)
        ingest.ingest_program(store, source_root=src)

        c_dead007 = retry.check_retry(
            store,
            domain="virtual-lab",
            params={"launch_mode": "edge", "ramp_s": 1e-6},
        )
        self.assertTrue(c_dead007["blocked"])
        self.assertIn("DEAD-007", [c["card_id"] for c in c_dead007["dead_cards"]])

        c_oneshot = retry.check_retry(
            store,
            domain="virtual-lab",
            params={"launch_mode": "oneshot", "ramp_s": 5e-6},
        )
        self.assertFalse(c_oneshot["blocked"])

        c_win001 = retry.check_retry(
            store,
            domain="simulation",
            tags=["engine1", "pss", "resonant", "gf180", "asap7", "50k", "mac-row"],
        )
        self.assertFalse(c_win001["blocked"])

        c_3f4 = retry.check_retry(
            store,
            domain="magnetics",
            params={"core": "3F4", "gapped": True, "freq_mhz": 1.0},
            tags=["3f4", "gapped", "coil"],
        )
        self.assertFalse(c_3f4["blocked"])

        c_fr67_ungapped = retry.check_retry(
            store,
            domain="magnetics",
            params={"core": "Fair-Rite 67 RM6", "gapped": False, "freq_mhz": 1.0},
        )
        self.assertTrue(c_fr67_ungapped["blocked"])
        self.assertIn("DEAD-001", [c["card_id"] for c in c_fr67_ungapped["dead_cards"]])

        c_fr67_gapped = retry.check_retry(
            store,
            domain="magnetics",
            params={"core": "Fair-Rite 67 RM6", "gapped": True, "freq_mhz": 1.0},
        )
        self.assertFalse(c_fr67_gapped["blocked"])

        if LIVE_E4_RUNS.is_dir():
            for path in sorted(LIVE_E4_RUNS.rglob("*.json")):
                data = json.loads(path.read_text(encoding="utf-8"))
                if not isinstance(data, dict) or not isinstance(data.get("case"), dict):
                    continue
                rel = path.relative_to(LIVE_E4_RUNS).with_suffix("")
                phys = {
                    k: v
                    for k, v in data["case"].items()
                    if k not in ingest_engines.E4_SKIP_CASE_KEYS and v is not None
                }
                if rel.parts and rel.parts[0].startswith("invalid_"):
                    phys["netlist_variant"] = rel.parts[0]
                chk = retry.check_retry(store, domain="virtual-lab", params=phys)
                if data.get("passed") is True:
                    self.assertFalse(chk["blocked"], f"false positive on {rel}")
                else:
                    self.assertTrue(chk["blocked"], f"false negative on {rel}")


if __name__ == "__main__":
    unittest.main()
