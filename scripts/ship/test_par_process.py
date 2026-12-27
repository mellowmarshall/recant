import json
import os
import signal
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

from test_par_test import PAR_TEST, gone

TIER3_SOLVER = PAR_TEST.parent / "tier3-solver.sh"

GUARD_SECS = 0.60
GRACE_SECS = 0.05
WAIT_SLICE_SECS = 0.05
SLACK_SECS = 10
BACKSTOP_SECS = 30

STUBBORN = """#!/usr/bin/env bash
trap '' TERM INT
sleep 60 &
echo "$$ $!" > {pids}.tmp && mv {pids}.tmp {pids}
wait
"""

STUBBORN_GRANDCHILD = """#!/usr/bin/env bash
(trap '' TERM INT; exec sleep 60 >/dev/null 2>&1) &
echo "$$ $!" > {pids}.tmp && mv {pids}.tmp {pids}
wait
"""

STUBBORN_TRACK = """#!/usr/bin/env bash
trap '' TERM INT
sleep 60 &
echo "$$ $!" >> {pids}
wait
"""

FAST_FAIL = """#!/usr/bin/env bash
until [ -f {pids} ]; do read -rt 0.02 <> <(:) || true; done
exit 101
"""

DRIVER_PRELUDE = """
import os, signal, subprocess, sys
sys.path.insert(0, {ship!r})
import par_process
"""

EARLY_SIGNAL = DRIVER_PRELUDE + """
class SignalledPopen(subprocess.Popen):
    def __init__(self, *args, **kwargs):
        if {when!r} == "before":
            os.kill(os.getpid(), signal.SIGTERM)
        super().__init__(*args, **kwargs)
        if {when!r} == "after":
            os.kill(os.getpid(), signal.SIGTERM)
        with open({spawned!r}, "w") as out:
            out.write(str(self.pid))

par_process.subprocess.Popen = SignalledPopen
sys.exit(par_process._run_passthrough([{exe!r}]))
"""

SIGNAL_STATE = DRIVER_PRELUDE + """
signal.signal(signal.SIGINT, signal.SIG_DFL)
probe = [sys.executable, "-c", (
    "import signal;"
    "blocked = signal.pthread_sigmask(signal.SIG_BLOCK, []);"
    "stop = [signal.SIGTERM, signal.SIGINT];"
    "defaults = [signal.SIG_DFL, signal.default_int_handler];"
    "ok = not blocked and [signal.getsignal(s) for s in stop] == defaults;"
    "raise SystemExit(0 if ok else 7)"
)]
passthrough = par_process._run_passthrough(probe)
runner = par_process._Runner().run("probe", probe)[1]
sys.exit(passthrough or runner)
"""

SIGNAL_AT_RESTORE = DRIVER_PRELUDE + """
install = signal.signal
calls = []

def signalled(signum, handler):
    calls.append(signum)
    if len(calls) == 3:
        os.kill(os.getpid(), signal.SIGTERM)
    return install(signum, handler)

signal.signal = signalled
sys.exit(par_process._run_passthrough(["true"]))
"""

SIGNAL_TO_OTHER_THREAD = DRIVER_PRELUDE + """
import runpy, threading, time

def notify():
    while not os.path.exists({pids!r}):
        time.sleep(0.01)
    time.sleep(0.05)
    signal.pthread_kill(threading.get_ident(), signal.SIGTERM)

threading.Thread(target=notify, daemon=True).start()
sys.argv = {argv!r}
runpy.run_path(sys.argv[0], run_name="__main__")
"""

SIGNAL_WHILE_LOCKED = DRIVER_PRELUDE + """
import threading, time
runner = par_process._Runner()

def on_signal(signum, frame):
    runner.abort_all()
    sys.exit(128 + signum)

signal.signal(signal.SIGTERM, on_signal)
threading.Thread(target=runner.run, args=("stubborn", [{exe!r}])).start()
while not os.path.exists({pids!r}):
    time.sleep(0.02)
with runner._lock:
    os.kill(os.getpid(), signal.SIGTERM)
    time.sleep(30)
"""


class Tree:
    def __init__(self, root: Path, name: str, body: str) -> None:
        self.dir = root / name
        self.dir.mkdir()
        self.pids = self.dir / "pids"
        self.exe = self.script("stubborn", body)

    def script(self, name: str, body: str) -> str:
        path = self.dir / name
        path.write_text(body.format(pids=self.pids), encoding="utf-8")
        path.chmod(path.stat().st_mode | stat.S_IEXEC)
        return str(path)

    def tier3(self, solver: Path = TIER3_SOLVER) -> list[str]:
        path = self.dir / "manifest.json"
        tracks = [
            ("recant-smt", "certs"),
            ("recant-smt", "certs_backend"),
            ("recant-smt", "certs_opt"),
            ("recant-smt", "certs_cgen_netlist"),
            ("recant-cli", "cli_prove"),
            ("recant-core-model", "model"),
        ]
        entries = []
        for pkg, target in tracks:
            exe = self.script(target, STUBBORN_TRACK)
            entries.append(
                {
                    "label": f"{pkg}::{target}",
                    "pkg": pkg,
                    "target": target,
                    "kind": ["test"],
                    "exe": exe,
                    "cwd": str(self.dir),
                }
            )
        path.write_text(json.dumps(entries), encoding="utf-8")
        return ["bash", str(solver), "--manifest", str(path)]

    def solver_signalled_in_cleanup(self) -> Path:
        text = TIER3_SOLVER.read_text(encoding="utf-8")
        start = "\ncleanup() {\n"
        if text.count(start) != 1:
            raise AssertionError("tier3-solver.sh must define cleanup() once")
        path = self.dir / "tier3-solver.sh"
        path.write_text(text.replace(start, start + '  kill -TERM "$$"\n'), encoding="utf-8")
        return path

    def par_test(self, *exes: str) -> list[str]:
        path = self.dir / "manifest.json"
        entries = [
            {
                "label": f"pkg::{Path(exe).name}",
                "pkg": "pkg",
                "target": Path(exe).name,
                "kind": ["test"],
                "exe": exe,
                "cwd": str(self.dir),
            }
            for exe in exes
        ]
        path.write_text(json.dumps(entries), encoding="utf-8")
        return [sys.executable, str(PAR_TEST), "--manifest", str(path)]

    def live(self, settle: float = 0.05) -> list[int]:
        if not self.pids.exists():
            return []
        pids = map(int, self.pids.read_text(encoding="utf-8").split())
        if settle <= 0:
            out = []
            for pid in pids:
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    continue
                try:
                    state = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8").rsplit(")", 1)[1].split()[0]
                except (OSError, IndexError):
                    state = ""
                if state != "Z":
                    out.append(pid)
            return out
        return [pid for pid in pids if not gone(pid, timeout=settle)]


class SignalSafetyTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.addCleanup(self.kill_trees)

    def kill_trees(self) -> None:
        for pids in self.root.glob("*/pids"):
            for pid in map(int, pids.read_text(encoding="utf-8").split()):
                try:
                    group = os.getpgid(pid)
                    if group != os.getpgrp():
                        os.killpg(group, signal.SIGKILL)
                except OSError:
                    pass

    def both_paths(self, body: str) -> list[tuple[Tree, list[str]]]:
        runner = Tree(self.root, "runner", body)
        passthrough = Tree(self.root, "passthrough", body)
        return [
            (runner, [*runner.par_test(runner.exe), "--workers", "1", "--", "--ignored"]),
            (
                passthrough,
                [*passthrough.par_test(passthrough.exe), "--run-one", "-p", "pkg", "--test", "stubborn"],
            ),
        ]

    def _test_env(self, grace: float = GRACE_SECS) -> dict[str, str]:
        env = os.environ.copy()
        env["RECANT_PAR_KILL_GRACE_SECS"] = str(grace)
        env["RECANT_PAR_WAIT_SLICE_SECS"] = str(WAIT_SLICE_SECS)
        return env

    def start(self, cmd: list[str], grace: float = GRACE_SECS) -> subprocess.Popen[bytes]:
        proc = subprocess.Popen(
            cmd, env=self._test_env(grace), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
        )
        self.addCleanup(proc.wait)
        self.addCleanup(proc.kill)
        return proc

    def wait_for(self, tree: Tree) -> None:
        deadline = time.monotonic() + SLACK_SECS
        while not tree.pids.exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertTrue(tree.pids.exists(), "the test process never started")

    def assert_gone(self, tree: Tree) -> None:
        for pid in map(int, tree.pids.read_text(encoding="utf-8").split()):
            self.assertTrue(gone(pid), f"process {pid} survived")

    def assert_ends(self, runs: list[tuple[Tree, subprocess.Popen[bytes]]], rc: int, secs: float) -> None:
        deadline = time.monotonic() + secs + SLACK_SECS
        for tree, proc in runs:
            with self.subTest(case=tree.dir.name):
                self.assertEqual(proc.wait(timeout=max(0.1, deadline - time.monotonic())), rc)
                self.assert_gone(tree)

    def test_guard_ends_a_tree_that_ignores_sigterm(self) -> None:
        guard = ["timeout", "-k", str(BACKSTOP_SECS), str(GUARD_SECS)]
        runs = [(tree, self.start([*guard, *cmd])) for tree, cmd in self.both_paths(STUBBORN)]
        self.assert_ends(runs, 124, GUARD_SECS + GRACE_SECS)

    def test_sigterm_ends_a_grandchild_that_outlives_its_parent(self) -> None:
        runs = [(tree, self.start(cmd)) for tree, cmd in self.both_paths(STUBBORN_GRANDCHILD)]
        for tree, proc in runs:
            self.wait_for(tree)
            proc.terminate()
        self.assert_ends(runs, 143, GRACE_SECS)

    def test_repeated_signals_end_the_tree_without_a_deadlock(self) -> None:
        grace = 0.20
        runs = [(tree, self.start(cmd, grace=grace)) for tree, cmd in self.both_paths(STUBBORN)]
        for tree, _ in runs:
            self.wait_for(tree)
        for i, signum in enumerate((signal.SIGTERM, signal.SIGINT, signal.SIGTERM, signal.SIGTERM)):
            for _, proc in runs:
                proc.send_signal(signum)
            time.sleep(0.06 if i == 0 else 0.015)
        self.assert_ends(runs, 143, grace)

    def test_failing_binary_ends_a_sibling_that_ignores_sigterm(self) -> None:
        tree = Tree(self.root, "fail-fast", STUBBORN)
        cmd = tree.par_test(tree.exe, tree.script("fast_fail", FAST_FAIL))
        proc = self.start([*cmd, "--workers", "2", "--", "--ignored"])
        self.assert_ends([(tree, proc)], 1, GRACE_SECS)

    def test_signal_during_popen_leaves_no_child(self) -> None:
        runs = []
        for when in ("before", "after"):
            tree = Tree(self.root, when, STUBBORN)
            code = EARLY_SIGNAL.format(
                ship=str(PAR_TEST.parent), when=when, exe=tree.exe, spawned=str(tree.dir / "spawned")
            )
            runs.append((tree, self.start([sys.executable, "-c", code])))
        for tree, proc in runs:
            with self.subTest(when=tree.dir.name):
                self.assertEqual(proc.wait(timeout=GRACE_SECS + SLACK_SECS), 143)
                self.assertTrue(gone(int((tree.dir / "spawned").read_text(encoding="utf-8"))))
                if tree.pids.exists():
                    self.assert_gone(tree)

    def test_tier3_solver_ends_only_after_its_tests(self) -> None:
        guard = Tree(self.root, "guard", STUBBORN)
        repeated = Tree(self.root, "repeated", STUBBORN)
        forced = Tree(self.root, "forced", STUBBORN)
        runs = [
            (guard, 124, ["timeout", "-k", str(BACKSTOP_SECS), str(GUARD_SECS), *guard.tier3()]),
            (repeated, 143, repeated.tier3()),
            (forced, 143, forced.tier3(forced.solver_signalled_in_cleanup())),
        ]
        procs = [
            subprocess.Popen(
                cmd,
                cwd=PAR_TEST.parents[2],
                env=self._test_env(),
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
            for _, _, cmd in runs
        ]
        for proc in procs:
            self.addCleanup(proc.wait)
            self.addCleanup(proc.kill)
        deadline = time.monotonic() + SLACK_SECS
        for tree in (repeated, forced):
            # 2 concurrent slots (certs + aux chain) x 2 pids each = 4 live processes.
            while len(tree.live(settle=0.0)) < 4 and time.monotonic() < deadline:
                time.sleep(0.01)
            self.assertEqual(len(tree.live(settle=0.0)), 4, "the tracks never started")
        os.killpg(procs[2].pid, signal.SIGTERM)
        for _ in range(3):
            os.killpg(procs[1].pid, signal.SIGTERM)
            time.sleep(0.02)
        for (tree, rc, _), proc in reversed(list(zip(runs, procs))):
            with self.subTest(case=tree.dir.name):
                self.assertEqual(proc.wait(timeout=GUARD_SECS + GRACE_SECS + SLACK_SECS), rc)
                self.assertEqual(tree.live(), [], "the solver script ended before its tests")

    def test_signal_after_the_child_ends_is_not_lost(self) -> None:
        code = SIGNAL_AT_RESTORE.format(ship=str(PAR_TEST.parent))
        self.assertEqual(self.start([sys.executable, "-c", code]).wait(timeout=SLACK_SECS), 143)

    def test_signal_that_does_not_interrupt_the_wait_is_handled(self) -> None:
        runs = []
        for tree, cmd in self.both_paths(STUBBORN):
            code = SIGNAL_TO_OTHER_THREAD.format(
                ship=str(PAR_TEST.parent), pids=str(tree.pids), argv=cmd[1:]
            )
            runs.append((tree, self.start([sys.executable, "-c", code])))
        self.assert_ends(runs, 143, GRACE_SECS)

    def test_children_start_with_default_unblocked_stop_signals(self) -> None:
        code = SIGNAL_STATE.format(ship=str(PAR_TEST.parent))
        self.assertEqual(self.start([sys.executable, "-c", code]).wait(timeout=SLACK_SECS), 0)

    def test_signal_while_the_runner_lock_is_held_does_not_deadlock(self) -> None:
        tree = Tree(self.root, "locked", STUBBORN)
        code = SIGNAL_WHILE_LOCKED.format(
            ship=str(PAR_TEST.parent), exe=tree.exe, pids=str(tree.pids)
        )
        self.assert_ends([(tree, self.start([sys.executable, "-c", code]))], 143, GRACE_SECS)

    def test_invalid_env_timeouts_fall_back_to_safe_defaults(self) -> None:
        probe = DRIVER_PRELUDE.format(ship=str(PAR_TEST.parent)) + (
            "assert par_process.KILL_GRACE_SECS == 2.0, par_process.KILL_GRACE_SECS\n"
            "assert par_process.WAIT_SLICE_SECS == 1.0, par_process.WAIT_SLICE_SECS\n"
            "assert par_process._env_float('0.25', 2.0) == 0.25\n"
        )
        for bad in ("", "abc", "0", "-1", "-0.0", "nan", "inf", "-inf"):
            with self.subTest(bad=bad):
                env = os.environ.copy()
                env["RECANT_PAR_KILL_GRACE_SECS"] = bad
                env["RECANT_PAR_WAIT_SLICE_SECS"] = bad
                out = subprocess.run(
                    [sys.executable, "-c", probe], env=env, capture_output=True, text=True, timeout=SLACK_SECS
                )
                self.assertEqual(out.returncode, 0, out.stderr)


if __name__ == "__main__":
    unittest.main()
