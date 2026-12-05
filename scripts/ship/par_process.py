from __future__ import annotations

import os
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path


class _Runner:
    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._cancel = threading.Event()
        self._active: set[subprocess.Popen[str]] = set()
        self._aborted: set[int] = set()

    def abort_all(self) -> None:
        with self._lock:
            self._cancel.set()
            procs = list(self._active)
            for proc in procs:
                self._aborted.add(proc.pid)
        for proc in procs:
            try:
                os.killpg(proc.pid, signal.SIGTERM)
            except OSError:
                try:
                    proc.terminate()
                except OSError:
                    pass

    def run(
        self,
        label: str,
        cmd: list[str],
        cwd: Path | None = None,
        env: dict[str, str] | None = None,
    ) -> tuple[str, int, float, str, str, bool]:
        with self._lock:
            if self._cancel.is_set():
                return (label, 0, 0.0, "", "", True)
            sys.stderr.write(f"par-test: start {label}\n")
            sys.stderr.flush()
            t0 = time.monotonic()
            proc = subprocess.Popen(
                cmd,
                cwd=str(cwd) if cwd is not None else None,
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                start_new_session=True,
            )
            self._active.add(proc)
        out, err = proc.communicate()
        elapsed = time.monotonic() - t0
        with self._lock:
            self._active.discard(proc)
            was_aborted = proc.pid in self._aborted
        if not was_aborted:
            sys.stderr.write(f"par-test: done  {label} ({elapsed:.1f}s, exit {proc.returncode})\n")
            sys.stderr.flush()
        return (label, proc.returncode, elapsed, out, err, was_aborted)


class _SignalExit(BaseException):
    def __init__(self, signum: int) -> None:
        super().__init__()
        self.signum = signum


def _run_passthrough(
    cmd: list[str], cwd: Path | None = None, env: dict[str, str] | None = None
) -> int:
    proc = subprocess.Popen(
        cmd,
        cwd=str(cwd) if cwd is not None else None,
        env=env,
        start_new_session=True,
    )
    prev_term = signal.getsignal(signal.SIGTERM)
    prev_int = signal.getsignal(signal.SIGINT)

    def _forward(signum: int, _frame: object) -> None:
        try:
            os.killpg(proc.pid, signum)
        except OSError:
            pass
        raise _SignalExit(signum)

    signal.signal(signal.SIGTERM, _forward)
    signal.signal(signal.SIGINT, _forward)
    try:
        return proc.wait()
    except _SignalExit as exc:
        try:
            proc.wait(timeout=2)
        except (subprocess.TimeoutExpired, _SignalExit):
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except OSError:
                pass
            proc.wait()
        return 128 + exc.signum
    finally:
        signal.signal(signal.SIGTERM, prev_term)
        signal.signal(signal.SIGINT, prev_int)
