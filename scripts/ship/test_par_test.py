import json
import os
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

PAR_TEST = Path(__file__).resolve().parent / "par-test.py"


class ParTestFailFastTests(unittest.TestCase):
    def test_first_failing_binary_aborts_slow_siblings_and_flushes_output(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            fast_fail = root / "fast_fail.sh"
            fast_fail.write_text(
                "#!/usr/bin/env bash\n"
                "echo 'test bad_case ... FAILED'\n"
                "echo 'assertion failed' >&2\n"
                "exit 101\n",
                encoding="utf-8",
            )
            fast_fail.chmod(fast_fail.stat().st_mode | stat.S_IEXEC)

            slow_ok = root / "slow_ok.sh"
            slow_ok.write_text(
                "#!/usr/bin/env bash\n"
                "sleep 30\n"
                "echo 'test result: ok. 1 passed; 0 failed'\n",
                encoding="utf-8",
            )
            slow_ok.chmod(slow_ok.stat().st_mode | stat.S_IEXEC)

            manifest = root / "manifest.json"
            manifest.write_text(
                json.dumps(
                    [
                        {
                            "label": "pkg-slow::slow",
                            "pkg": "pkg-slow",
                            "target": "slow",
                            "kind": ["test"],
                            "exe": str(slow_ok),
                            "cwd": str(root),
                        },
                        {
                            "label": "pkg-fast::fail",
                            "pkg": "pkg-fast",
                            "target": "fail",
                            "kind": ["test"],
                            "exe": str(fast_fail),
                            "cwd": str(root),
                        },
                    ]
                ),
                encoding="utf-8",
            )

            t0 = time.monotonic()
            proc = subprocess.run(
                [
                    sys.executable,
                    str(PAR_TEST),
                    "--manifest",
                    str(manifest),
                    "--workers",
                    "2",
                    "--",
                    "--ignored",
                ],
                capture_output=True,
                text=True,
                env=os.environ.copy(),
                check=False,
            )
            elapsed = time.monotonic() - t0
            self.assertEqual(proc.returncode, 1)
            self.assertLess(elapsed, 5.0, f"expected fail-fast < 5s, took {elapsed:.2f}s")
            self.assertIn("Running pkg-fast::fail (exit 101)", proc.stdout)
            self.assertIn("test bad_case ... FAILED", proc.stdout)
            self.assertIn("assertion failed", proc.stderr)

    def test_run_one_sigterm_terminates_process_group_grandchildren(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            pid_file = root / "grandchild.pid"
            runner_sh = root / "runner.sh"
            runner_sh.write_text(
                "#!/usr/bin/env bash\n"
                "sleep 60 &\n"
                f"echo $! > {pid_file}\n"
                "wait\n",
                encoding="utf-8",
            )
            runner_sh.chmod(runner_sh.stat().st_mode | stat.S_IEXEC)
            manifest = root / "manifest.json"
            manifest.write_text(
                json.dumps(
                    [
                        {
                            "label": "recant-smt::certs",
                            "pkg": "recant-smt",
                            "target": "certs",
                            "kind": ["test"],
                            "exe": str(runner_sh),
                            "cwd": str(root),
                        }
                    ]
                ),
                encoding="utf-8",
            )
            proc = subprocess.Popen(
                [
                    sys.executable,
                    str(PAR_TEST),
                    "--run-one",
                    "--manifest",
                    str(manifest),
                    "-p",
                    "recant-smt",
                    "--test",
                    "certs",
                ],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            deadline = time.monotonic() + 5.0
            while not pid_file.exists() and time.monotonic() < deadline:
                time.sleep(0.02)
            self.assertTrue(pid_file.exists(), "grandchild pid file was not written")
            grandchild_pid = int(pid_file.read_text(encoding="utf-8").strip())
            proc.terminate()
            proc.communicate(timeout=5.0)
            self.assertNotEqual(proc.returncode, 0)
            with self.assertRaises(ProcessLookupError):
                os.kill(grandchild_pid, 0)

    def test_tier3_solver_fail_fast_reaps_sibling_track_grandchildren(self) -> None:
        tier3 = PAR_TEST.parent / "tier3-solver.sh"
        repo_root = PAR_TEST.parent.parent.parent
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            pid_file = root / "certs_grandchild.pid"
            slow_certs = root / "slow_certs.sh"
            slow_certs.write_text(
                "#!/usr/bin/env bash\n"
                "sleep 60 &\n"
                f"echo $! > {pid_file}\n"
                "wait\n",
                encoding="utf-8",
            )
            slow_certs.chmod(slow_certs.stat().st_mode | stat.S_IEXEC)
            fast_cli = root / "fast_cli.sh"
            fast_cli.write_text(
                "#!/usr/bin/env bash\n"
                f"for _ in $(seq 1 100); do [ -f {pid_file} ] && break; sleep 0.02; done\n"
                "exit 101\n",
                encoding="utf-8",
            )
            fast_cli.chmod(fast_cli.stat().st_mode | stat.S_IEXEC)
            manifest = root / "manifest.json"
            manifest.write_text(
                json.dumps(
                    [
                        {
                            "label": "recant-smt::certs",
                            "pkg": "recant-smt",
                            "target": "certs",
                            "kind": ["test"],
                            "exe": str(slow_certs),
                            "cwd": str(root),
                        },
                        {
                            "label": "recant-cli::cli",
                            "pkg": "recant-cli",
                            "target": "cli",
                            "kind": ["test"],
                            "exe": str(fast_cli),
                            "cwd": str(root),
                        },
                    ]
                ),
                encoding="utf-8",
            )
            t0 = time.monotonic()
            proc = subprocess.run(
                [
                    "bash",
                    str(tier3),
                    "--manifest",
                    str(manifest),
                    "--packages",
                    "recant-smt,recant-cli",
                ],
                cwd=str(repo_root),
                capture_output=True,
                text=True,
                check=False,
            )
            elapsed = time.monotonic() - t0
            self.assertEqual(proc.returncode, 101)
            self.assertLess(elapsed, 5.0, f"expected tier3 fail-fast < 5s, took {elapsed:.2f}s")
            self.assertTrue(pid_file.exists(), "sibling track never spawned grandchild")
            grandchild_pid = int(pid_file.read_text(encoding="utf-8").strip())
            with self.assertRaises(ProcessLookupError):
                os.kill(grandchild_pid, 0)


if __name__ == "__main__":
    unittest.main()
