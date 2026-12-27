"""Unit tests for scripts/ship/ci_budget.py (#2632)."""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_budget  # noqa: E402


class CiBudgetTests(unittest.TestCase):
    def test_honors_ship_queue_ci_cores_over_workers_bounded_by_cores_and_ram(self) -> None:
        # SHIP_QUEUE_CI_CORES takes precedence over SHIP_QUEUE_CI_WORKERS (suite count).
        total, src = ci_budget.compute_total_budget(
            16, load1=4.3, avail_mem_mb=48362, env_workers="4", env_cores="9"
        )
        self.assertEqual(total, 9)
        self.assertEqual(src, "env:SHIP_QUEUE_CI_CORES")

        # Falls back to SHIP_QUEUE_CI_WORKERS when SHIP_QUEUE_CI_CORES is unset.
        total_w, src_w = ci_budget.compute_total_budget(20, load1=18.0, avail_mem_mb=16384, env_workers="12")
        self.assertEqual(total_w, 12)
        self.assertEqual(src_w, "env:SHIP_QUEUE_CI_WORKERS")

        # Memory cap still protects RAM-constrained hosts even with env override.
        mem_capped, _ = ci_budget.compute_total_budget(20, load1=0.0, avail_mem_mb=2048, env_cores="12")
        self.assertEqual(mem_capped, 4)

        capped, _ = ci_budget.compute_total_budget(8, load1=0.0, avail_mem_mb=32768, env_workers="32")
        self.assertEqual(capped, 8)

        floored, _ = ci_budget.compute_total_budget(8, load1=0.0, avail_mem_mb=32768, env_workers="1")
        self.assertEqual(floored, 2)

        single, _ = ci_budget.compute_total_budget(1, load1=0.0, avail_mem_mb=4096, env_workers="4")
        self.assertEqual(single, 1)

    def test_invalid_env_falls_back_to_load_aware(self) -> None:
        for bad in ("", "auto", "-2", "0", "abc"):
            total, src = ci_budget.compute_total_budget(16, load1=0.0, avail_mem_mb=32768, env_workers=bad)
            self.assertEqual(src, "load-aware", bad)
            self.assertEqual(total, 16, bad)

    def test_load_and_memory_scale_smoothly_in_2_to_n(self) -> None:
        idle, _ = ci_budget.compute_total_budget(20, load1=0.0, avail_mem_mb=24576)
        busy, _ = ci_budget.compute_total_budget(20, load1=20.0, avail_mem_mb=24576)
        overloaded, _ = ci_budget.compute_total_budget(20, load1=80.0, avail_mem_mb=24576)
        extreme, _ = ci_budget.compute_total_budget(20, load1=240.0, avail_mem_mb=24576)
        low_mem, _ = ci_budget.compute_total_budget(20, load1=0.0, avail_mem_mb=2048)
        after_build, _ = ci_budget.compute_total_budget(
            20, load1=18.0, avail_mem_mb=4800, runnable_other=1
        )

        self.assertEqual(idle, 20)
        self.assertEqual(busy, 10)  # 50% fair share when another full job runs
        self.assertGreater(busy, overloaded)
        self.assertEqual(extreme, 2)
        self.assertEqual(low_mem, 4)
        # Under 4.8 GiB available RAM, memory cap keeps total safe (<= 9) without starving to 1x1.
        self.assertGreaterEqual(after_build, 8)
        self.assertLessEqual(after_build, 10)

    def test_compute_build_jobs_caps_parallel_rustc_links_by_ram(self) -> None:
        # 15 GiB host with 4.8 GiB available: cap Cargo -j to 2 (keeps 2 GiB reserve).
        self.assertEqual(ci_budget.compute_build_jobs(20, 20, avail_mem_mb=4800), 2)
        # 15 GiB host with 6.6 GiB available: cap Cargo -j to 3.
        self.assertEqual(ci_budget.compute_build_jobs(20, 20, avail_mem_mb=6600), 3)
        # 15 GiB host with 12 GiB available: 8 build jobs (~1.25 GiB each + 2 GiB reserve).
        self.assertEqual(ci_budget.compute_build_jobs(20, 20, avail_mem_mb=12288), 8)
        # 32 GiB available on 16-core host: saturates all 16 cores.
        self.assertEqual(ci_budget.compute_build_jobs(16, 16, avail_mem_mb=32768), 16)
        # Tiny RAM still respects floor=2 (or 1 on 1-core).
        self.assertEqual(ci_budget.compute_build_jobs(20, 10, avail_mem_mb=1024), 2)
        self.assertEqual(ci_budget.compute_build_jobs(1, 1, avail_mem_mb=1024), 1)

    def test_allocate_tiers_respects_total_budget_with_and_without_overlap(self) -> None:
        for total in (1, 2, 4, 6, 10, 12, 13, 14, 16, 20, 32):
            with self.subTest(total=total):
                seq = ci_budget.allocate_tiers(total, overlap_t2_t3=False)
                self.assertGreaterEqual(seq["t1_workers"], 1)
                self.assertGreaterEqual(seq["t1_threads"], 1)
                self.assertLessEqual(seq["t1_workers"] * seq["t1_threads"], seq["t1_shard_budget"])
                if total >= 2:
                    self.assertLessEqual(2 * seq["t1_shard_budget"], total)

                ov = ci_budget.allocate_tiers(total, overlap_t2_t3=True)
                self.assertLessEqual(ov["t2_workers"] * ov["t2_threads"], ov["t2_shard_budget"])
                if total >= 4:
                    self.assertLessEqual(2 * (ov["t2_shard_budget"] + ov["t3_shard_budget"]), total)
                if total >= 18:
                    # Scales past static 2 workers per shard on idle large hosts.
                    self.assertGreater(seq["t1_workers"], 2)
                if 12 <= total <= 13:
                    # Keep 4 threads per Tier 3 shard so Z3 certs never starve at 2 threads.
                    self.assertEqual(ov["t2_workers"], 2)
                    self.assertGreaterEqual(ov["t3_shard_budget"], 4)
                if total >= 14:
                    # Tier 2 gets 3 parallel single-threaded workers per shard.
                    self.assertEqual(ov["t2_workers"], 3)
                    self.assertEqual(ov["t2_threads"], 1)

                ov12 = ci_budget.allocate_tiers(total, overlap_t2_t3=False, overlap_t1_t2=True)
                self.assertLessEqual(ov12["t1_workers"] * ov12["t1_threads"], ov12["t1_shard_budget"])
                self.assertLessEqual(ov12["t2_workers"] * ov12["t2_threads"], ov12["t2_shard_budget"])
                self.assertEqual(ov12["t2_threads"], 1)
                if total >= 4:
                    self.assertLessEqual(2 * (ov12["t1_shard_budget"] + ov12["t2_shard_budget"]), total)
                if total >= 22:
                    self.assertEqual(ov12["t2_workers"], 3)
                elif total >= 12:
                    self.assertEqual(ov12["t2_workers"], 2)
                else:
                    self.assertEqual(ov12["t2_workers"], 1)

                # overlap_t2_t3 takes precedence if both flags are passed.
                both = ci_budget.allocate_tiers(total, overlap_t2_t3=True, overlap_t1_t2=True)
                self.assertEqual(both, ov)

    def test_read_meminfo_loadavg_and_cli_output(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            mi = Path(td) / "meminfo"
            mi.write_text("MemTotal:       16384000 kB\nMemFree:         2048000 kB\nMemAvailable:   12288000 kB\n")
            self.assertEqual(ci_budget.read_avail_mem_mb(mi), 12000)

            la = Path(td) / "loadavg"
            la.write_text("12.50 10.00 8.00 5/1024 9999\n")
            self.assertEqual(ci_budget.read_runnable_other(la), 4)

        env = dict(os.environ)
        env["SHIP_QUEUE_CI_CORES"] = "12"
        env["SHIP_QUEUE_CI_WORKERS"] = "4"
        proc = subprocess.run(
            [
                sys.executable,
                str(Path(__file__).with_name("ci_budget.py")),
                "--cores",
                "20",
                "--avail-mem-mb",
                "12288",
                "--overlap-t2-t3",
            ],
            env=env,
            capture_output=True,
            text=True,
            check=True,
        )
        kv = dict(line.split("=", 1) for line in proc.stdout.strip().splitlines())
        self.assertEqual(int(kv["total_budget"]), 12)
        self.assertEqual(int(kv["build_jobs"]), 8)
        self.assertIn("env:SHIP_QUEUE_CI_CORES", proc.stderr)

        proc12 = subprocess.run(
            [
                sys.executable,
                str(Path(__file__).with_name("ci_budget.py")),
                "--cores",
                "20",
                "--avail-mem-mb",
                "12288",
                "--overlap-t1-t2",
            ],
            env=env,
            capture_output=True,
            text=True,
            check=True,
        )
        kv12 = dict(line.split("=", 1) for line in proc12.stdout.strip().splitlines())
        self.assertEqual(int(kv12["t1_shard_budget"]), 4)
        self.assertEqual(int(kv12["t2_shard_budget"]), 2)
        self.assertIn("overlap_t1_t2=1", proc12.stderr)


if __name__ == "__main__":
    unittest.main()
