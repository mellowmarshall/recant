from __future__ import annotations

import math
import os
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

def _env_float(raw: str | None, default: float) -> float:
    if not raw:
        return default
    try:
        val = float(raw)
    except ValueError:
        return default
    return val if math.isfinite(val) and val > 0 else default


KILL_GRACE_SECS = _env_float(os.environ.get("RECANT_PAR_KILL_GRACE_SECS"), 2.0)
WAIT_SLICE_SECS = _env_float(os.environ.get("RECANT_PAR_WAIT_SLICE_SECS"), 1.0)


def _signal_group(pid: int, signum: int) -> None:
    try:
        os.killpg(pid, signum)
    except OSError:
        pass


def _wait(proc: subprocess.Popen[bytes]) -> int:
    while True:
        try:
            return proc.wait(timeout=WAIT_SLICE_SECS)
        except subprocess.TimeoutExpired:
            continue


class _Runner:
    def __init__(self) -> None:
        self._lock = threading.RLock()
        self._cancelled = False
        self._escalating = False
        self._active: set[subprocess.Popen[str]] = set()
        self._aborted: set[int] = set()

    def abort_all(self) -> None:
        with self._lock:
            self._cancelled = True
            if threading.current_thread() is threading.main_thread():
                signal.signal(signal.SIGTERM, signal.SIG_IGN)
                signal.signal(signal.SIGINT, signal.SIG_IGN)
            for proc in self._active:
                self._aborted.add(proc.pid)
                _signal_group(proc.pid, signal.SIGTERM)
            escalate = bool(self._active) and not self._escalating
            self._escalating = self._escalating or escalate
        if escalate:
            timer = threading.Timer(KILL_GRACE_SECS, self._kill_survivors)
            timer.daemon = True
            timer.start()

    def _kill_survivors(self) -> None:
        with self._lock:
            for proc in self._active:
                _signal_group(proc.pid, signal.SIGKILL)

    def run(
        self,
        label: str,
        cmd: list[str],
        cwd: Path | None = None,
        env: dict[str, str] | None = None,
    ) -> tuple[str, int, float, str, str, bool]:
        with self._lock:
            if self._cancelled:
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
        if was_aborted:
            _signal_group(proc.pid, signal.SIGKILL)
        else:
            sys.stderr.write(f"par-test: done  {label} ({elapsed:.1f}s, exit {proc.returncode})\n")
            sys.stderr.flush()
        return (label, proc.returncode, elapsed, out, err, was_aborted)


def _run_passthrough(
    cmd: list[str], cwd: Path | None = None, env: dict[str, str] | None = None
) -> int:
    proc: subprocess.Popen[bytes] | None = None
    received: int | None = None
    escalation: threading.Timer | None = None

    def _stop(pid: int, signum: int) -> None:
        nonlocal escalation
        _signal_group(pid, signum)
        if escalation is None:
            escalation = threading.Timer(KILL_GRACE_SECS, _signal_group, (pid, signal.SIGKILL))
            escalation.daemon = True
            escalation.start()

    def _on_signal(signum: int, _frame: object) -> None:
        nonlocal received
        if received is None:
            received = signum
        if proc is not None:
            _stop(proc.pid, signum)

    prev_term = signal.signal(signal.SIGTERM, _on_signal)
    prev_int = signal.signal(signal.SIGINT, _on_signal)
    try:
        proc = subprocess.Popen(
            cmd,
            cwd=str(cwd) if cwd is not None else None,
            env=env,
            start_new_session=True,
        )
        if received is not None:
            _stop(proc.pid, received)
        returncode = _wait(proc)
        if received is not None:
            _signal_group(proc.pid, signal.SIGKILL)
    finally:
        signal.signal(signal.SIGTERM, prev_term)
        signal.signal(signal.SIGINT, prev_int)
    if escalation is not None:
        escalation.cancel()
    if received is None:
        return returncode
    _signal_group(proc.pid, signal.SIGKILL)
    return 128 + received
