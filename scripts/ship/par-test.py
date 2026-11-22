#!/usr/bin/env python3
"""Run pre-built Cargo workspace test binaries in parallel across CPU cores.

Usage:
  python3 scripts/ship/par-test.py [-- <libtest-args>...]

Runs `cargo test --workspace --locked --no-run --message-format=json` to locate
every compiled test binary and its package manifest directory, then executes all
binaries concurrently with each binary's `cwd` set to its package directory
(matching `cargo test`). When `--ignored` is not passed, also runs doc tests.
"""

from __future__ import annotations

import concurrent.futures
import json
import os
import subprocess
import sys
import time
from pathlib import Path


def discover_binaries() -> list[tuple[str, str, Path]]:
    proc = subprocess.run(
        ["cargo", "test", "--workspace", "--locked", "--no-run", "--message-format=json"],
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
    binaries: list[tuple[str, str, Path]] = []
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
        manifest_path = msg.get("manifest_path") or ""
        cwd = Path(manifest_path).parent if manifest_path else Path.cwd()
        label = f"{cwd.name}::{target.get('name', Path(exe).name)}"
        binaries.append((label, exe, cwd))
    binaries.sort(key=lambda item: item[0])
    return binaries


def run_binary(label: str, exe: str, cwd: Path, args: list[str]) -> tuple[str, int, str, str]:
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(cwd)
    sys.stderr.write(f"par-test: start {label}\n")
    sys.stderr.flush()
    t0 = time.monotonic()
    proc = subprocess.run(
        [exe, *args],
        cwd=str(cwd),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    elapsed = time.monotonic() - t0
    sys.stderr.write(f"par-test: done  {label} ({elapsed:.1f}s, exit {proc.returncode})\n")
    sys.stderr.flush()
    return (label, proc.returncode, proc.stdout, proc.stderr)


def run_doctests() -> tuple[str, int, str, str]:
    sys.stderr.write("par-test: start workspace::doc\n")
    sys.stderr.flush()
    t0 = time.monotonic()
    proc = subprocess.run(
        ["cargo", "test", "--workspace", "--locked", "--doc"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    elapsed = time.monotonic() - t0
    sys.stderr.write(f"par-test: done  workspace::doc ({elapsed:.1f}s, exit {proc.returncode})\n")
    sys.stderr.flush()
    return ("workspace::doc", proc.returncode, proc.stdout, proc.stderr)


def main(argv: list[str]) -> int:
    args = argv[1:]
    if args and args[0] == "--":
        args = args[1:]

    binaries = discover_binaries()
    include_docs = "--ignored" not in args
    workers = max(1, os.cpu_count() or 1)

    results: list[tuple[str, int, str, str]] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        futures = [pool.submit(run_binary, label, exe, cwd, args) for label, exe, cwd in binaries]
        if include_docs:
            futures.append(pool.submit(run_doctests))
        for fut in concurrent.futures.as_completed(futures):
            results.append(fut.result())

    results.sort(key=lambda r: r[0])
    failed = 0
    for label, rc, out, err in results:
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
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
