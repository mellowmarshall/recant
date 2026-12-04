#!/usr/bin/env python3
"""Run pre-built Cargo workspace test binaries in parallel across CPU cores.

Usage:
  python3 scripts/ship/par-test.py [--manifest FILE] [--workers N] [--test-threads N] [-- <libtest-args>...]
  python3 scripts/ship/par-test.py --write-manifest FILE
  python3 scripts/ship/par-test.py --run-one [--manifest FILE] -p PKG --test TARGET -- [<libtest-args>...]

Compiles workspace `--lib --test '*' --bin workloads` targets (guarded by
`crates/recant-cli/tests/cli/tiers.rs` against `cargo metadata` `src_path`
reachability so no `#[test]` in any crate can be missed) or reuses a pre-built
manifest written by `--write-manifest`, then executes binaries concurrently
longest-first with each binary's `cwd` and `CARGO_MANIFEST_DIR` set to its
package directory (matching `cargo test`). When `--ignored` is not passed, also
runs doc tests in parallel (`cargo test --workspace --locked --doc`).
"""

from __future__ import annotations

import concurrent.futures
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

# Heaviest test binaries start first so tail latency is minimized.
PRIORITY: dict[str, int] = {
    "recant-smt::certs": 0,
    "recant-lift::lift": 1,
    "recant-layout::recant_layout": 2,
    "recant-cli::cli": 3,
    "recant-engine::engine": 4,
    "recant-smt::backend_audit": 5,
    "recant-core-model::model": 6,
    "recant-backend::backend": 7,
    "recant-workloads::workloads": 8,
}

# Binary targets that contain unit #[test]s (no [lib] target).
# Verified against `cargo metadata` + `mod` reachability in tiers.rs.
TESTED_BINS: tuple[str, ...] = ("workloads",)

# Workspace-wide Tier 1 invariant test filters in `recant-cli --test cli`
# that scan sources across all crates and must run even when a scoped
# `--packages` selection omits `recant-cli` (PLAYBOOK §15, #902).
# Note: libtest matches substrings, so `budgets::` also includes `energy_budgets::`.
CLI_INVARIANT_FILTERS: tuple[str, ...] = (
    "tiers::",
    "budgets::",
    "cert_trust::",
    "fleet_reads::",
    "ship_select::",
)

_PKG_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"')


def package_name(manifest_path: Path) -> str:
    in_pkg = False
    try:
        for line in manifest_path.read_text(encoding="utf-8").splitlines():
            stripped = line.strip()
            if stripped.startswith("["):
                in_pkg = stripped == "[package]"
                continue
            if in_pkg:
                m = _PKG_NAME_RE.match(line)
                if m:
                    return m.group(1)
    except OSError:
        pass
    return manifest_path.parent.name


def _compile_test_artifacts(cmd: list[str]) -> list[dict[str, object]]:
    proc = subprocess.run(
        cmd,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        for line in proc.stdout.splitlines():
            if not line.startswith("{"):
                continue
            msg = json.loads(line)
            if msg.get("reason") == "compiler-message":
                rendered = (msg.get("message") or {}).get("rendered")
                if rendered:
                    sys.stderr.write(rendered)
        sys.stderr.write(proc.stderr)
        sys.exit(proc.returncode)

    seen: set[str] = set()
    binaries: list[dict[str, object]] = []
    for line in proc.stdout.splitlines():
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        if msg.get("reason") != "compiler-artifact":
            continue
        exe = msg.get("executable")
        profile = msg.get("profile") or {}
        if not exe or not profile.get("test"):
            continue
        if exe in seen:
            continue
        seen.add(exe)
        target = msg.get("target") or {}
        manifest_str = msg.get("manifest_path") or ""
        cwd = Path(manifest_str).parent if manifest_str else Path.cwd()
        pkg = package_name(Path(manifest_str)) if manifest_str else cwd.name
        tgt_name = str(target.get("name", Path(exe).name))
        kind = list(target.get("kind") or [])
        if kind == ["bin"] and tgt_name not in TESTED_BINS:
            continue
        binaries.append({
            "label": f"{pkg}::{tgt_name}",
            "pkg": pkg,
            "target": tgt_name,
            "kind": kind,
            "exe": str(exe),
            "cwd": str(cwd),
        })
    return binaries


def discover_binaries(packages: list[str] | None = None) -> list[dict[str, object]]:
    cmd = ["cargo", "test"]
    if packages:
        for pkg in packages:
            cmd.extend(["-p", pkg])
        # `--tests` builds every lib/integration-test/bin test harness for the
        # selected packages without failing when a package has no `tests/` dir
        # or no `[lib]` target.
        cmd.append("--tests")
    else:
        cmd.append("--workspace")
        cmd.extend(["--lib", "--test", "*"])
        for bin_name in TESTED_BINS:
            cmd.extend(["--bin", bin_name])
    cmd.extend(["--locked", "--no-run", "--message-format=json"])
    binaries = _compile_test_artifacts(cmd)
    # Pre-build `recant-cli --test cli` during Stage 1 when a scoped run omits
    # `recant-cli`, so Tier 1 runs `CLI_INVARIANT_FILTERS` directly from the
    # manifest without compiling inside Tier 1's 300 s hang guard.
    if packages and "recant-cli" not in packages:
        inv_cmd = [
            "cargo",
            "test",
            "-p",
            "recant-cli",
            "--test",
            "cli",
            "--locked",
            "--no-run",
            "--message-format=json",
        ]
        for item in _compile_test_artifacts(inv_cmd):
            item["invariants_only"] = True
            binaries.append(item)
    binaries.sort(key=lambda item: str(item["label"]))
    return binaries


def load_manifest(path: Path) -> list[dict[str, object]]:
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, list):
        sys.stderr.write(f"par-test: invalid manifest {path}\n")
        sys.exit(2)
    return data


def write_manifest(path: Path, binaries: list[dict[str, object]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    tmp.write_text(json.dumps(binaries, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, path)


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


def run_binary(
    runner: _Runner, label: str, exe: str, cwd: Path, args: list[str]
) -> tuple[str, int, float, str, str, bool]:
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(cwd)
    return runner.run(label, [exe, *args], cwd=cwd, env=env)


def run_doctests(
    runner: _Runner, packages: list[str] | None = None
) -> tuple[str, int, float, str, str, bool]:
    cmd = ["cargo", "test"]
    if packages:
        doc_pkgs = [p for p in packages if p != "recant-baseline-firmware"]
        if not doc_pkgs:
            sys.stderr.write("par-test: start workspace::doc\n")
            sys.stderr.write("par-test: done  workspace::doc (0.0s, exit 0)\n")
            sys.stderr.flush()
            return ("workspace::doc", 0, 0.0, "", "", False)
        for pkg in doc_pkgs:
            cmd.extend(["-p", pkg])
    else:
        cmd.append("--workspace")
    cmd.extend(["--locked", "--doc"])
    return runner.run("workspace::doc", cmd)


def run_cli_invariants(runner: _Runner) -> tuple[str, int, float, str, str, bool]:
    """Run workspace-wide tier, budget, and trust invariants when a scoped run omits recant-cli."""
    return runner.run(
        "recant-cli::invariants",
        [
            "cargo",
            "test",
            "--locked",
            "-p",
            "recant-cli",
            "--test",
            "cli",
            "--",
            *CLI_INVARIANT_FILTERS,
        ],
    )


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


def run_one(
    manifest: Path | None,
    pkg: str,
    target: str,
    libtest_args: list[str],
    test_threads: int | None = None,
) -> int:
    run_args = list(libtest_args)
    if test_threads is not None and not any(
        a == "--test-threads" or a.startswith("--test-threads=") for a in run_args
    ):
        run_args.extend(["--test-threads", str(test_threads)])
    if manifest is None:
        return _run_passthrough(
            ["cargo", "test", "--locked", "-p", pkg, "--test", target, "--", *run_args]
        )

    binaries = load_manifest(manifest)
    matches = [
        b
        for b in binaries
        if not b.get("invariants_only")
        and b.get("pkg") == pkg
        and b.get("target") == target
        and "test" in (b.get("kind") or [])
    ]
    if len(matches) != 1:
        sys.stderr.write(
            f"par-test: expected 1 manifest entry for -p {pkg} --test {target}, got {len(matches)}\n"
        )
        return 2
    entry = matches[0]
    cwd = Path(str(entry["cwd"]))
    exe = str(entry["exe"])
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(cwd)
    return _run_passthrough([exe, *run_args], cwd=cwd, env=env)


def schedule_order(binaries: list[dict[str, object]]) -> list[dict[str, object]]:
    def key(entry: dict[str, object]) -> tuple[int, int, str]:
        label = str(entry["label"])
        try:
            size = -os.path.getsize(str(entry["exe"]))
        except OSError:
            size = 0
        return (PRIORITY.get(label, 100), size, label)

    return sorted(binaries, key=key)


def main(argv: list[str]) -> int:
    manifest: Path | None = None
    write_path: Path | None = None
    one_mode = False
    one_pkg: str | None = None
    one_target: str | None = None
    workers_arg: int | None = None
    test_threads_arg: int | None = None
    packages_arg: list[str] | None = None
    libtest_args: list[str] = []

    i = 1
    while i < len(argv):
        arg = argv[i]
        if arg == "--":
            libtest_args = argv[i + 1 :]
            break
        if arg == "--manifest" and i + 1 < len(argv):
            manifest = Path(argv[i + 1])
            i += 2
        elif arg == "--write-manifest" and i + 1 < len(argv):
            write_path = Path(argv[i + 1])
            i += 2
        elif arg == "--workers" and i + 1 < len(argv):
            workers_arg = max(1, int(argv[i + 1]))
            i += 2
        elif arg == "--test-threads" and i + 1 < len(argv):
            test_threads_arg = max(1, int(argv[i + 1]))
            i += 2
        elif arg == "--packages" and i + 1 < len(argv):
            raw_pkgs = [p.strip() for p in argv[i + 1].split(",") if p.strip()]
            packages_arg = raw_pkgs or None
            i += 2
        elif arg == "--run-one":
            one_mode = True
            i += 1
        elif arg == "-p" and i + 1 < len(argv):
            one_pkg = argv[i + 1]
            i += 2
        elif arg == "--test" and i + 1 < len(argv):
            one_target = argv[i + 1]
            i += 2
        else:
            libtest_args = argv[i:]
            break

    if write_path is not None:
        t0 = time.monotonic()
        binaries = discover_binaries(packages_arg)
        write_manifest(write_path, binaries)
        elapsed = time.monotonic() - t0
        sys.stderr.write(
            f"par-test: built {len(binaries)} test binaries in {elapsed:.1f}s -> {write_path}\n"
        )
        return 0

    if one_mode:
        if not one_pkg or not one_target:
            sys.stderr.write("par-test: --run-one requires -p PKG --test TARGET\n")
            return 2
        return run_one(manifest, one_pkg, one_target, libtest_args, test_threads_arg)

    all_binaries = load_manifest(manifest) if manifest is not None else discover_binaries(packages_arg)
    invariants_entry = next(
        (b for b in all_binaries if b.get("invariants_only") or b.get("label") == "recant-cli::cli"), None
    )
    binaries = [b for b in all_binaries if not b.get("invariants_only")]
    if packages_arg:
        pkg_set = set(packages_arg)
        binaries = [b for b in binaries if str(b.get("pkg")) in pkg_set]
    include_docs = "--ignored" not in libtest_args
    workers = workers_arg if workers_arg is not None else max(1, os.cpu_count() or 1)
    run_args = list(libtest_args)
    if test_threads_arg is not None and not any(
        a == "--test-threads" or a.startswith("--test-threads=") for a in run_args
    ):
        run_args.extend(["--test-threads", str(test_threads_arg)])

    t_run0 = time.monotonic()
    results: list[tuple[str, int, float, str, str]] = []
    ordered = schedule_order(binaries)
    runner = _Runner()
    prev_term = signal.getsignal(signal.SIGTERM)
    prev_int = signal.getsignal(signal.SIGINT)

    def _on_signal(signum: int, _frame: object) -> None:
        runner.abort_all()
        sys.exit(128 + signum)

    signal.signal(signal.SIGTERM, _on_signal)
    signal.signal(signal.SIGINT, _on_signal)
    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
            futures: list[concurrent.futures.Future[tuple[str, int, float, str, str, bool]]] = []
            # Start doc tests (and scoped workspace invariants) first so Cargo's
            # target lock is released quickly for playbook overlap.
            if include_docs:
                futures.append(pool.submit(run_doctests, runner, packages_arg))
                if packages_arg and "recant-cli" not in packages_arg:
                    if invariants_entry is not None:
                        futures.append(
                            pool.submit(
                                run_binary,
                                runner,
                                "recant-cli::invariants",
                                str(invariants_entry["exe"]),
                                Path(str(invariants_entry["cwd"])),
                                list(CLI_INVARIANT_FILTERS),
                            )
                        )
                    else:
                        futures.append(pool.submit(run_cli_invariants, runner))
            futures.extend(
                pool.submit(
                    run_binary,
                    runner,
                    str(entry["label"]),
                    str(entry["exe"]),
                    Path(str(entry["cwd"])),
                    run_args,
                )
                for entry in ordered
            )
            for fut in concurrent.futures.as_completed(futures):
                label, rc, elapsed, out, err, was_aborted = fut.result()
                if was_aborted:
                    continue
                results.append((label, rc, elapsed, out, err))
                if rc != 0:
                    runner.abort_all()
    finally:
        signal.signal(signal.SIGTERM, prev_term)
        signal.signal(signal.SIGINT, prev_int)

    wall = time.monotonic() - t_run0
    slowest = sorted(results, key=lambda r: r[2], reverse=True)[:5]
    results.sort(key=lambda r: r[0])
    failed = 0
    for label, rc, _elapsed, out, err in results:
        if rc != 0:
            failed += 1
            sys.stdout.write(f"     Running {label} (exit {rc})\n")
            sys.stdout.write(out)
            if err:
                sys.stderr.write(err)
        else:
            sys.stdout.write(f"     Running {label}\n")
            for line in out.splitlines():
                if line.startswith(("test result:", "running ")):
                    sys.stdout.write(f"{line}\n")
    if slowest:
        top = " ".join(f"{label}={elapsed:.1f}s" for label, _, elapsed, _, _ in slowest)
        sys.stderr.write(f"par-test: slowest targets: {top} (wall={wall:.1f}s)\n")
        sys.stderr.flush()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
