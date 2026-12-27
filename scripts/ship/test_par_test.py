import json
import importlib.util
import io
import os
import re
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path
from unittest import mock

PAR_TEST = Path(__file__).resolve().parent / "par-test.py"
sys.path.insert(0, str(PAR_TEST.parent))
spec = importlib.util.spec_from_file_location("par_test", PAR_TEST)
par_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(par_test)


def gone(pid: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        try:
            state = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8").rsplit(")", 1)[1].split()[0]
        except (OSError, IndexError):
            state = ""
        if state == "Z":
            return True
        time.sleep(0.02)
    return False


class ParShardTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.temp = tempfile.TemporaryDirectory()
        cls.root = Path(cls.temp.name)
        cls.entries = []
        for target, names in (
            ("multi", ["zeta", "alpha", "beta", "tier2_a", "tier2_b", "tier2_c", "solver"]),
            ("single", ["tier2_single"]),
            ("empty", []),
        ):
            source = cls.root / f"{target}.rs"
            source.write_text("\n".join(
                '#[test]\n' + ('#[ignore]\n' if name.startswith("tier2_") or name == "solver" else '')
                + f'fn {name}() {{ assert_eq!(std::env::current_dir().unwrap(), '
                'std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap())); }'
                for name in names
            ))
            exe = cls.root / target
            subprocess.run(["rustc", "--test", str(source), "-o", str(exe)], check=True, capture_output=True)
            for suffix in (range(4) if target == "single" else range(1)):
                label = f"pkg::{target}{suffix}"
                cls.entries.append(dict(label=label, pkg="pkg", target=target + str(suffix),
                                        kind=["test"], exe=str(exe), cwd=str(cls.root)))
        cls.manifest = cls.root / "manifest.json"
        cls.manifest.write_text(json.dumps(list(reversed(cls.entries))))

    @classmethod
    def tearDownClass(cls) -> None:
        cls.temp.cleanup()

    def test_partition_preserves_real_libtest_filters_and_single_binary_balance(self) -> None:
        for args, multi, single in (
            ([], ["alpha", "beta", "solver", "tier2_a", "tier2_b", "tier2_c", "zeta"], ["tier2_single"]),
            (["--ignored", "tier2_"], ["tier2_a", "tier2_b", "tier2_c"], ["tier2_single"]),
            (["--ignored", "--exact", "tier2_a", "tier2_c", "solver", "--skip", "solver"], ["tier2_a", "tier2_c"], []),
            (["--ignored", "--skip", "tier2_b", "--skip", "solver"], ["tier2_a", "tier2_c"], ["tier2_single"]),
        ):
            for count in (1, 2, 3, 8):
                with self.subTest(args=args, count=count):
                    full = par_test.shard_tests(self.entries, args, (0, 1))
                    self.assertEqual(full["pkg::multi0"], multi)
                    self.assertEqual(full["pkg::single0"], single)
                    self.assertEqual(full["pkg::empty0"], [])
                    all_shards = [par_test.shard_tests(list(reversed(self.entries)), args, (k, count))
                                  for k in range(count)]
                    for label, expected in full.items():
                        joined = [name for shard in all_shards for name in shard[label]]
                        self.assertEqual(sorted(joined), expected)
                        self.assertEqual(len(joined), len(set(joined)))
                    singles = sorted(label for label, names in full.items() if len(names) == 1)
                    for index, label in enumerate(singles):
                        self.assertEqual(all_shards[index % count][label], full[label])
                    for k, selected in enumerate(all_shards):
                        executed = []
                        original = par_test.run_binary

                        def record(runner, label, exe, cwd, command):
                            executed.extend((label, name) for name in command[command.index("--test-threads") + 2:])
                            return original(runner, label, exe, cwd, command)

                        with mock.patch.object(par_test, "run_binary", side_effect=record), \
                                mock.patch.object(par_test, "run_doctests", return_value=("doc", 0, 0, "", "", False)), \
                                redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                            rc = par_test.main([str(PAR_TEST), "--manifest", str(self.manifest),
                                                "--workers", "2", "--shard", f"{k}/{count}", "--", *args])
                        self.assertEqual(rc, 0)
                        self.assertEqual(sorted(executed), sorted((label, name) for label, names in selected.items() for name in names))

    def test_run_one_exact_ignored_skip_and_empty_selection(self) -> None:
        for target, names in (("multi0", ["tier2_a", "tier2_c"]), ("single0", ["tier2_single"])):
            executed = []
            for k in range(2):
                proc = subprocess.run([
                    sys.executable, "-B", str(PAR_TEST), "--run-one", "--manifest", str(self.manifest),
                    "--shard", f"{k}/2", "-p", "pkg", "--test", target, "--",
                    "--ignored", "--exact", *names, "solver", "--skip", "solver",
                ], text=True, capture_output=True, check=True)
                executed.extend(re.findall(r"^test (\S+) \.\.\. ok$", proc.stdout, re.MULTILINE))
            self.assertEqual(sorted(executed), names)

    def test_invalid_shards_and_empty_chunk_never_run_all_tests(self) -> None:
        for value in ("-1/2", "2/2", "0/0", "1", "0/2/3", "x/2"):
            with self.assertRaises(ValueError):
                par_test.parse_shard(value)
        self.assertEqual(par_test.shard_commands([], [], 2), [])
        names = [f"test_{i}_" + "x" * 10000 for i in range(100)]
        chunks = par_test.shard_commands(names, ["--ignored"], 3)
        self.assertGreater(len(chunks), 1)
        self.assertEqual([name for chunk in chunks for name in chunk[4:]], names)

    def test_docs_and_scoped_invariants_use_opposite_shards(self) -> None:
        for k in range(2):
            result = ("extra", 0, 0, "", "", False)
            with mock.patch.object(par_test, "run_doctests", return_value=result) as docs, \
                    mock.patch.object(par_test, "run_workspace_invariants", return_value=result) as invariants, \
                    redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                rc = par_test.main([str(PAR_TEST), "--manifest", str(self.manifest),
                                    "--packages", "absent", "--shard", f"{k}/2"])
            self.assertEqual(rc, 0)
            self.assertEqual(docs.call_count, int(k == 0))
            self.assertEqual(invariants.call_count, int(k == 1))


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
                f"echo $! > {pid_file}.tmp && mv {pid_file}.tmp {pid_file}\n"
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
            self.assertTrue(gone(grandchild_pid), f"grandchild {grandchild_pid} survived")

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
                f"echo $! > {pid_file}.tmp && mv {pid_file}.tmp {pid_file}\n"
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
                            "label": "recant-cli::cli_prove",
                            "pkg": "recant-cli",
                            "target": "cli_prove",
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
                    "--targets",
                    json.dumps({"recant-smt": ["certs"], "recant-cli": ["cli_prove"]}),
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
            self.assertTrue(gone(grandchild_pid), f"grandchild {grandchild_pid} survived")

    def test_tier3_solver_bounds_threads_within_shard_budget(self) -> None:
        tier3 = PAR_TEST.parent / "tier3-solver.sh"
        repo_root = PAR_TEST.parent.parent.parent
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            log_file = root / "threads.log"
            probe = root / "probe.sh"
            probe.write_text(
                "#!/usr/bin/env bash\n"
                "prev=''\n"
                "threads=''\n"
                "for a in \"$@\"; do\n"
                "  if [ \"$prev\" = '--test-threads' ]; then threads=\"$a\"; fi\n"
                "  prev=\"$a\"\n"
                "done\n"
                f"echo \"$threads\" >> {log_file}\n",
                encoding="utf-8",
            )
            probe.chmod(probe.stat().st_mode | stat.S_IEXEC)
            manifest = root / "manifest.json"
            manifest.write_text(
                json.dumps(
                    [
                        {
                            "label": label,
                            "pkg": pkg,
                            "target": target,
                            "kind": ["test"],
                            "exe": str(probe),
                            "cwd": str(root),
                        }
                        for label, pkg, target in [
                            ("recant-smt::certs", "recant-smt", "certs"),
                            ("recant-smt::certs_backend", "recant-smt", "certs_backend"),
                            ("recant-smt::certs_opt", "recant-smt", "certs_opt"),
                            ("recant-smt::certs_cgen_netlist", "recant-smt", "certs_cgen_netlist"),
                            ("recant-cli::cli_prove", "recant-cli", "cli_prove"),
                            ("recant-core-model::model", "recant-core-model", "model"),
                        ]
                    ]
                ),
                encoding="utf-8",
            )
            for budget in (1, 2, 6, 12):
                log_file.unlink(missing_ok=True)
                proc = subprocess.run(
                    [
                        "bash",
                        str(tier3),
                        "--manifest",
                        str(manifest),
                        "--test-threads",
                        str(budget),
                    ],
                    cwd=str(repo_root),
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                recorded = [int(x) for x in log_file.read_text(encoding="utf-8").splitlines() if x]
                self.assertEqual(len(recorded), 6, f"budget={budget}: {recorded}")
                if budget < 3:
                    self.assertTrue(all(t == budget for t in recorded), f"budget={budget}: {recorded}")
                else:
                    # 2-slot LPT: Slot 1 (`certs`) + Slot 2 (5 sequential aux tracks)
                    # share `budget` so max(certs) + min(aux) == budget.
                    self.assertEqual(len(set(recorded)), 2, f"budget={budget}: {recorded}")
                    self.assertEqual(max(recorded) + min(recorded), budget, f"budget={budget}: {recorded}")


    def test_split_chunks_preserve_exact_coverage_and_weighted_lpt(self) -> None:
        self.assertLess(
            par_test.PRIORITY["recant-cli::cli"],
            par_test.PRIORITY["recant-layout::recant_layout"],
        )
        self.assertIn("recant-cli::cli", par_test.SPLIT_BINARIES)
        self.assertNotIn("recant-smt::certs", par_test.SPLIT_BINARIES)
        self.assertEqual(par_test.chunk_count("recant-cli::cli", 1), 1)
        self.assertEqual(par_test.chunk_count("recant-cli::cli", 2), 2)
        self.assertEqual(par_test.chunk_count("recant-cli::cli", 8), par_test.MAX_SPLIT_CHUNKS)
        self.assertEqual(par_test.chunk_count("recant-smt::certs", 8, total_weight=100.0, test_count=100), 1)
        self.assertEqual(par_test.chunk_count("recant-ast::recant_ast", 4), 1)
        self.assertGreater(par_test.chunk_count("recant-ast::recant_ast", 4, total_weight=25.0, test_count=10), 1)
        names = [f"mod_{i // 3}::test_{i}" for i in range(15)]
        cmds = par_test.shard_commands(names, [], 3, chunks=4)
        self.assertEqual(len(cmds), 4)
        seen = [name for cmd in cmds for name in cmd[cmd.index("--test-threads") + 2:]]
        self.assertEqual(sorted(seen), sorted(names))
        self.assertEqual(len(seen), len(set(seen)))
        self.assertEqual(len(par_test.shard_commands(["a", "b"], [], 2, chunks=4)), 2)
        self.assertEqual(par_test.shard_commands([], [], 2, chunks=4), [])

        # Weighted LPT isolates stragglers into dedicated earliest chunks so
        # alphabetical order never delays them behind lighter tests.
        t2_names = [
            "a_fast::tier2_a",
            "b_fast::tier2_b",
            "selfhost_emit::tier2_stage1_c_matches_every_run_line_and_compiles_its_own_source",
            "cost_pisa::tier2_pisa_worst_cases_cover_the_core_on_every_example_run",
        ]
        wcmds = par_test.shard_weighted_commands(t2_names, ["--ignored", "tier2_"], 2, chunks=3, label="recant-cli::cli")
        self.assertEqual(len(wcmds), 3)
        self.assertEqual(wcmds[0][1][-1], "selfhost_emit::tier2_stage1_c_matches_every_run_line_and_compiles_its_own_source")
        self.assertEqual(wcmds[1][1][-1], "cost_pisa::tier2_pisa_worst_cases_cover_the_core_on_every_example_run")

    def test_discover_binaries_uses_tests_flag_and_supports_narrow_targets(self) -> None:
        recorded: list[list[str]] = []

        def fake_compile(cmd: list[str]) -> list[dict[str, object]]:
            recorded.append(list(cmd))
            if "--test" in cmd and "invariants" in cmd:
                return [{"label": "recant-meter-budgets::invariants", "pkg": "recant-meter-budgets", "target": "invariants", "kind": ["test"], "exe": "/x/inv", "cwd": "/x"}]
            return []

        with mock.patch.object(par_test, "_compile_test_artifacts", side_effect=fake_compile):
            par_test.discover_binaries(None)
            par_test.discover_binaries(["recant-cli"], {"recant-cli": ["recant_cli", "cli_fmt"]})
            par_test.discover_binaries(["recant-workloads"], {"recant-workloads": ["workloads"]})
            par_test.discover_binaries(["recant-baseline-firmware"], {"recant-baseline-firmware": ["workloads"]})

        self.assertEqual(len(recorded), 7)
        ws_cmd, narrow_cmd, inv_cmd = recorded[:3]
        self.assertIn("--workspace", ws_cmd)
        self.assertIn("--tests", ws_cmd)
        self.assertIn("-p", narrow_cmd)
        self.assertIn("recant-cli", narrow_cmd)
        self.assertIn("--lib", narrow_cmd)
        self.assertIn("--test", narrow_cmd)
        self.assertIn("cli_fmt", narrow_cmd)
        self.assertNotIn("--tests", narrow_cmd)
        self.assertIn("recant-meter-budgets", inv_cmd)
        self.assertIn("invariants", inv_cmd)
        wl_cmd = next(c for c in recorded if "recant-workloads" in c)
        self.assertIn("--test", wl_cmd)
        self.assertNotIn("--bin", wl_cmd)
        fw_cmd = next(c for c in recorded if "recant-baseline-firmware" in c)
        self.assertIn("--bin", fw_cmd)
        self.assertNotIn("--test", fw_cmd)

        ign = {"q16_round_div::z3_ignored"}
        wcmds = par_test.shard_weighted_commands(
            ["q16_round_div::z3_ignored", "fast::unit_a"],
            [],
            2,
            chunks=2,
            label="recant-smt::certs",
            ignored=ign,
        )
        weights_by_test = {cmd[-1]: w for w, cmd in wcmds}
        self.assertEqual(weights_by_test["q16_round_div::z3_ignored"], 0.0)
        self.assertGreater(weights_by_test["fast::unit_a"], 0.0)

    def test_compile_test_artifacts_filters_bins_and_non_test_profiles(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            pkg_dir = Path(td) / "demo"
            pkg_dir.mkdir()
            manifest = pkg_dir / "Cargo.toml"
            manifest.write_text('[package]\nname = "demo-pkg"\n', encoding="utf-8")
            events = [
                {"reason": "compiler-artifact", "executable": "/x/lib", "profile": {"test": True}, "target": {"name": "demo_lib", "kind": ["lib"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/it", "profile": {"test": True}, "target": {"name": "it", "kind": ["test"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/wl", "profile": {"test": True}, "target": {"name": "workloads", "kind": ["bin"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/skipbin", "profile": {"test": True}, "target": {"name": "other_bin", "kind": ["bin"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/nontest", "profile": {"test": False}, "target": {"name": "workloads", "kind": ["bin"]}, "manifest_path": str(manifest)},
            ]
            fake_proc = mock.Mock(
                stdout=io.StringIO("\n".join(json.dumps(e) for e in events) + "\n"),
                stderr=io.StringIO(""),
            )
            fake_proc.wait.return_value = 0
            with mock.patch.object(par_test.subprocess, "Popen", return_value=fake_proc):
                bins = par_test._compile_test_artifacts(["cargo", "test"])
        labels = [b["label"] for b in bins]
        self.assertEqual(labels, ["demo-pkg::demo_lib", "demo-pkg::it", "demo-pkg::workloads"])


if __name__ == "__main__":
    unittest.main()
