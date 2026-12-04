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


if __name__ == "__main__":
    unittest.main()
