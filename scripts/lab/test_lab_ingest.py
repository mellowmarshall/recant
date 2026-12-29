from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

try:
    from scripts.lab import db, ingest, ingest_engine3, query, retry, schema
except ImportError:
    import db
    import ingest
    import ingest_engine3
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

    def test_unified_params_normalization_drops_empty_and_metadata(self) -> None:
        p1 = {
            "Rows": 32.0,
            "freq_hz": 1e6,
            "coil": " rm8 ",
            "options": "",
            "coil_json": None,
            "coil_id": "x",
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
        self.assertNotIn("options", json.loads(rec["params_json"]))

    def test_empty_engine3_dir_has_zero_hardcoded_metrics(self) -> None:
        src = self.root / "src"
        (src / "sim-engine3-spice-check").mkdir(parents=True)
        e3_runs, e3_metrics = ingest_engine3.collect_engine3_runs(src)
        self.assertEqual(e3_runs, [])
        self.assertEqual(e3_metrics, {})

        store = self.root / "store"
        ingest.ingest_program(store, source_root=src)
        cards = {c["card_id"]: c for c in query.query_store(store)["cards"]}
        self.assertNotIn("WIN-002", cards)
        self.assertIn("HYP-002", cards)
        self.assertEqual(cards["HYP-002"]["measured"], {})
        self.assertEqual(cards["HYP-002"]["evidence_ids"], [])
        self.assertNotIn("91.62", cards["HYP-002"]["summary"])

        (src / "sim-engine3-spice-check" / "only_one.cir").write_text(
            "* deck\n", encoding="utf-8"
        )
        store2 = self.root / "store_unmeasured"
        ingest.ingest_program(store2, source_root=src)
        cards2 = {c["card_id"]: c for c in query.query_store(store2)["cards"]}
        self.assertNotIn("WIN-002", cards2)
        self.assertEqual(cards2["HYP-002"]["measured"], {"local_cir_decks": 1})
        self.assertNotIn("9c8d7b82", cards2["HYP-002"]["summary"])

    def test_verdicts_prevalidation_and_manual_edge_preservation(self) -> None:
        src = self.root / "src"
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

        t1 = src / "track1-reversible-discovery" / "routeb"
        t1.mkdir(parents=True)
        (t1 / "oracle.json").write_text(
            json.dumps({"status": "PASS", "verified": True}),
            encoding="utf-8",
        )
        m4 = src / "moonshot4-test"
        m4.mkdir(parents=True)
        (m4 / "REPORT.md").write_text(
            "# Moonshot 4\n\n## Conclusion\n\n**PASS (Verified).**\n",
            encoding="utf-8",
        )

        store = self.root / "store"
        summary = ingest.ingest_program(store, source_root=src)
        self.assertEqual(summary["skipped_unparseable_json"], 1)
        by_id = {
            r["run_id"]: r["verdict"]
            for r in query.query_store(store, limit=100)["runs"]
        }
        self.assertEqual(by_id["artifact-track6-mac-2d-pex-mac-2d-pex-results"], "FAIL")
        self.assertEqual(by_id["artifact-track6-mac-2d-pex-plain-dump"], "INDEXED")
        self.assertEqual(by_id["report-moonshot4-test"], "PASS")
        self.assertEqual(
            by_id["artifact-track1-reversible-discovery-routeb-oracle"], "PASS"
        )

        db.link_records(
            store,
            {
                "src_id": "DEAD-005",
                "dst_id": "HYP-005",
                "relation": "FEEDS_INTO",
                "notes": "Custom manual edge note",
            },
        )
        re_res = ingest.ingest_program(store, source_root=src)
        self.assertEqual(re_res["edges_changed"], 0)
        self.assertGreater(re_res["edges_preserved"], 0)
        edges = query.query_store(store, limit=100)["edges"]
        edge = [
            e for e in edges if e["src_id"] == "DEAD-005" and e["dst_id"] == "HYP-005"
        ][0]
        self.assertEqual(edge["notes"], "Custom manual edge note")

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
        ingest.ingest_program(store, source_root=src)
        win1 = [
            c
            for c in query.query_store(store, kind="WIN")["cards"]
            if c["card_id"] == "WIN-001"
        ][0]
        self.assertEqual(win1["title"], "Manual custom title")

    def test_raw_engine4_cases_and_win002_promotion_on_live_artifacts(self) -> None:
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

        self.assertFalse(
            retry.check_retry(
                store,
                domain="virtual-lab",
                params={"launch_mode": "oneshot", "ramp_s": 5e-6},
            )["blocked"]
        )
        self.assertFalse(
            retry.check_retry(
                store,
                domain="simulation",
                tags=["engine1", "pss", "resonant", "gf180", "asap7", "50k", "mac-row"],
            )["blocked"]
        )
        self.assertFalse(
            retry.check_retry(
                store,
                domain="magnetics",
                params={"core": "3F4", "gapped": True, "freq_mhz": 1.0},
                tags=["3f4", "gapped", "coil"],
            )["blocked"]
        )

        if LIVE_E4_RUNS.is_dir():
            cards = {c["card_id"]: c for c in query.query_store(store)["cards"]}
            self.assertIn("HYP-002", cards)
            self.assertNotIn("WIN-002", cards)
            self.assertEqual(cards["HYP-002"]["measured"].get("commit"), "12928382ffa5")
            self.assertEqual(cards["HYP-002"]["measured"].get("live_decks"), 22)
            self.assertNotIn("9c8d7b82", cards["HYP-002"]["summary"])

            raw_pass = raw_fail = inv_fail = 0
            for path in sorted(LIVE_E4_RUNS.rglob("*.json")):
                data = json.loads(path.read_text(encoding="utf-8"))
                if not isinstance(data, dict) or not isinstance(data.get("case"), dict):
                    continue
                rel = path.relative_to(LIVE_E4_RUNS).with_suffix("")
                raw_case = dict(data["case"])
                is_invalid = bool(rel.parts and rel.parts[0].startswith("invalid_"))
                if data.get("passed") is True:
                    chk = retry.check_retry(
                        store, domain="virtual-lab", params=raw_case
                    )
                    raw_pass += 1
                    self.assertFalse(chk["blocked"], f"false positive on {rel}")
                elif not is_invalid:
                    chk = retry.check_retry(
                        store, domain="virtual-lab", params=raw_case
                    )
                    raw_fail += 1
                    self.assertTrue(chk["blocked"], f"false negative on {rel}")
                else:
                    variant_case = dict(raw_case, netlist_variant=rel.parts[0])
                    chk = retry.check_retry(
                        store, domain="virtual-lab", params=variant_case
                    )
                    inv_fail += 1
                    self.assertTrue(chk["blocked"], f"variant miss on {rel}")
            self.assertGreaterEqual(raw_pass, 99)
            self.assertGreaterEqual(raw_fail, 19)
            self.assertGreaterEqual(inv_fail, 0)

        var_src = self.root / "var_src" / "sim-engine4-virtual-lab" / "runs"
        var_src.mkdir(parents=True)
        (var_src / "invalid_pb0").mkdir()
        shared_case = {
            "tag": "probe_chip_TT",
            "corner": "TT",
            "vdd": 1.8,
            "options": "",
            "launch": "oneshot",
            "ramp_s": 5e-6,
        }
        (var_src / "probe_chip_TT.json").write_text(
            json.dumps({"tag": "probe_chip_TT", "case": shared_case, "passed": True}),
            encoding="utf-8",
        )
        (var_src / "invalid_pb0" / "probe_chip_TT.json").write_text(
            json.dumps(
                {
                    "tag": "probe_chip_TT",
                    "case": shared_case,
                    "passed": False,
                    "error": "StepError: pb0",
                }
            ),
            encoding="utf-8",
        )
        var_store = self.root / "var_store"
        ingest.ingest_program(
            var_store, source_root=self.root / "var_src", include_cards=False
        )
        self.assertFalse(
            retry.check_retry(
                var_store, domain="virtual-lab", params=dict(shared_case)
            )["blocked"]
        )
        self.assertTrue(
            retry.check_retry(
                var_store,
                domain="virtual-lab",
                params=dict(shared_case, netlist_variant="invalid_pb0"),
            )["blocked"]
        )

    def test_ingest_prevalidates_before_jsonl_append_and_corrupt_tail_fails_closed(
        self,
    ) -> None:
        store = self.root / "store"
        db.init_store(store)
        db.log_run(
            store,
            {
                "run_id": "report-moonshot4-bad",
                "domain": "simulation",
                "params": {"directory": "moonshot4-bad", "kind": "report"},
                "verdict": "FAIL",
            },
        )
        runs_jsonl = schema.paths_for_root(store)[1]
        size_before = runs_jsonl.stat().st_size

        src = self.root / "src_guard"
        m4 = src / "moonshot4-bad"
        m4.mkdir(parents=True)
        (m4 / "REPORT.md").write_text("# M4\n\n**PASS.**\n", encoding="utf-8")
        (m4 / "extra.json").write_text(json.dumps({"passed": True}), encoding="utf-8")
        with self.assertRaises(ValueError):
            ingest.ingest_program(
                store, source_root=src, include_cards=False, overwrite_manual=True
            )
        self.assertEqual(runs_jsonl.stat().st_size, size_before)

        with open(runs_jsonl, "ab") as fh:
            fh.write(b'{"run_id":"torn-tail"')
        with self.assertRaises(ValueError):
            retry.check_retry(store, domain="simulation")
        with self.assertRaises(ValueError):
            db.log_run(
                store,
                {
                    "run_id": "after-corrupt",
                    "domain": "simulation",
                    "verdict": "PASS",
                },
            )


if __name__ == "__main__":
    unittest.main()
