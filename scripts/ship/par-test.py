#!/usr/bin/env python3
"""Run pre-built Cargo workspace test binaries in parallel via weighted LPT.

Usage:
  python3 scripts/ship/par-test.py [--manifest FILE] [--workers N] [--test-threads N] [--packages P1,P2] [--targets JSON] [-- <libtest-args>...]
  python3 scripts/ship/par-test.py --write-manifest FILE [--packages P1,P2] [--targets JSON]
  python3 scripts/ship/par-test.py --run-one [--manifest FILE] -p PKG --test TARGET [--shard K/N] [--test-threads N] -- [<libtest-args>...]

Compiles workspace `--tests` targets (respecting `required-features` such as
`opt-in`, and filtering `bin` harnesses to `TESTED_BINS`, guarded by
`crates/recant-meter-budgets/tests/invariants/tiers.rs` against `cargo metadata`
`src_path` reachability so no `#[test]` in any crate can be missed) or reuses a
pre-built manifest written by `--write-manifest`, then executes binaries and
weighted LPT chunks concurrently heaviest-first with each binary's `cwd` and
`CARGO_MANIFEST_DIR` set to its package directory (matching `cargo test`).
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

from par_plan import (
    MAX_SPLIT_CHUNKS as MAX_SPLIT_CHUNKS,
    PRIORITY as PRIORITY,
    SPLIT_BINARIES as SPLIT_BINARIES,
    build_work_items,
    chunk_count as chunk_count,
    execute_work_items,
    filter_binaries,
)
from par_process import _Runner, _run_passthrough
from par_shard import (
    parse_shard,
    shard_commands as shard_commands,
    shard_tests,
    shard_weighted_commands,
)

# Binary targets that contain unit #[test]s (no [lib] target).
# Verified against `cargo metadata` + `mod` reachability in tiers.rs.
TESTED_BINS: tuple[str, ...] = ("workloads",)
# Exact (package, target) pairs for tested binary harnesses so integration
# test targets sharing a bin name (e.g. `recant-workloads --test workloads`)
# still compile via `--test` rather than `--bin`.
TESTED_BIN_PKGS: frozenset[tuple[str, str]] = frozenset({
    ("recant-baseline-firmware", "workloads"),
})

# Dedicated workspace-wide Tier 1 invariant test target decoupled from
# `recant-cli` so leaf/scoped runs verify every invariant without rebuilding
# the CLI crate or its 19 dependencies (#2632).
INVARIANT_PKG = "recant-meter-budgets"
INVARIANT_TARGET = "invariants"
INVARIANT_LABEL = f"{INVARIANT_PKG}::{INVARIANT_TARGET}"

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
    proc = subprocess.Popen(
        cmd,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    stderr_chunks: list[str] = []

    def _drain_stderr() -> None:
        assert proc.stderr is not None
        for chunk in proc.stderr:
            stderr_chunks.append(chunk)

    err_thread = threading.Thread(target=_drain_stderr, daemon=True)
    err_thread.start()

    seen: set[str] = set()
    binaries: list[dict[str, object]] = []
    compiler_messages: list[str] = []
    t0 = time.monotonic()
    last_report = t0

    assert proc.stdout is not None
    for line in proc.stdout:
        line = line.rstrip("\r\n")
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        reason = msg.get("reason")
        if reason == "compiler-message":
            rendered = (msg.get("message") or {}).get("rendered")
            if rendered:
                compiler_messages.append(str(rendered))
            continue
        if reason != "compiler-artifact":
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
        now = time.monotonic()
        if now - last_report >= 15.0:
            sys.stderr.write(f"par-test: compiling ({len(binaries)} binaries ready, {now - t0:.0f}s)\n")
            sys.stderr.flush()
            last_report = now

    rc = proc.wait()
    err_thread.join()
    if rc != 0:
        for rendered in compiler_messages:
            sys.stderr.write(rendered)
        sys.stderr.write("".join(stderr_chunks))
        sys.exit(rc)
    return binaries


def _compile_narrow_package(pkg: str, allowed_targets: list[str]) -> list[dict[str, object]]:
    lib_name = pkg.replace("-", "_")
    cmd = ["cargo", "test", "-p", pkg]
    selected_any = False
    for tgt in allowed_targets:
        if tgt == lib_name:
            cmd.append("--lib")
            selected_any = True
        elif (pkg, tgt) in TESTED_BIN_PKGS:
            cmd.extend(["--bin", tgt])
            selected_any = True
        else:
            cmd.extend(["--test", tgt])
            selected_any = True
    if not selected_any:
        return []
    cmd.extend(["--locked", "--no-run", "--message-format=json"])
    return _compile_test_artifacts(cmd)


def discover_binaries(
    packages: list[str] | None = None,
    targets: dict[str, list[str]] | None = None,
) -> list[dict[str, object]]:
    binaries: list[dict[str, object]] = []
    narrow = targets or {}

    if not packages:
        cmd = ["cargo", "test", "--workspace", "--tests", "--locked", "--no-run", "--message-format=json"]
        binaries.extend(_compile_test_artifacts(cmd))
    else:
        full_pkgs = [p for p in packages if p not in narrow]
        if full_pkgs:
            cmd = ["cargo", "test"]
            for pkg in full_pkgs:
                cmd.extend(["-p", pkg])
            cmd.extend(["--tests", "--locked", "--no-run", "--message-format=json"])
            binaries.extend(_compile_test_artifacts(cmd))
        for pkg in packages:
            if pkg in narrow:
                binaries.extend(_compile_narrow_package(pkg, narrow[pkg]))

    # Always ensure workspace-wide invariants (`recant-meter-budgets --test invariants`)
    # are pre-built during Stage 1 when a scoped run omits them, so Tier 1 runs
    # all workspace invariants without compiling inside Tier 1 or rebuilding `recant-cli`.
    has_invariants = any(str(b.get("label")) == INVARIANT_LABEL for b in binaries)
    if packages and not has_invariants:
        inv_cmd = [
            "cargo",
            "test",
            "-p",
            INVARIANT_PKG,
            "--test",
            INVARIANT_TARGET,
            "--locked",
            "--no-run",
            "--message-format=json",
        ]
        for item in _compile_test_artifacts(inv_cmd):
            item["invariants_only"] = True
            binaries.append(item)

    dedup: dict[str, dict[str, object]] = {}
    for b in binaries:
        key = str(b["label"])
        if key not in dedup or not b.get("invariants_only"):
            dedup[key] = b
    return sorted(dedup.values(), key=lambda item: str(item["label"]))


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


def run_workspace_invariants(
    runner: _Runner, test_threads: int | None = None
) -> tuple[str, int, float, str, str, bool]:
    """Run workspace-wide tier, budget, trust, fleet, and selector invariants."""
    return runner.run(
        INVARIANT_LABEL,
        [
            "cargo",
            "test",
            "--locked",
            "-p",
            INVARIANT_PKG,
            "--test",
            INVARIANT_TARGET,
            "--",
            *(["--test-threads", str(test_threads)] if test_threads is not None else []),
        ],
    )


def run_one(
    manifest: Path | None,
    pkg: str,
    target: str,
    libtest_args: list[str],
    test_threads: int | None = None,
    shard: tuple[int, int] | None = None,
) -> int:
    run_args = list(libtest_args)
    if test_threads is not None and not any(
        a == "--test-threads" or a.startswith("--test-threads=") for a in run_args
    ):
        run_args.extend(["--test-threads", str(test_threads)])
    if manifest is None and shard is None:
        return _run_passthrough(
            ["cargo", "test", "--locked", "-p", pkg, "--test", target, "--", *run_args]
        )

    binaries = load_manifest(manifest) if manifest is not None else _compile_test_artifacts([
        "cargo", "test", "--locked", "-p", pkg, "--test", target,
        "--no-run", "--message-format=json",
    ])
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
    label = str(entry["label"])
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(cwd)

    if shard is None:
        return _run_passthrough([exe, *run_args], cwd=cwd, env=env)

    names = shard_tests(matches, libtest_args, shard)[label]
    if not names:
        return 0
    threads = test_threads or 1
    for _w, cmd in shard_weighted_commands(names, libtest_args, threads, chunks=1, label=label):
        rc = _run_passthrough([exe, *cmd], cwd=cwd, env=env)
        if rc != 0:
            return rc
    return 0


def _print_results(results: list[tuple[str, int, float, str, str]], wall: float) -> int:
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


def main(argv: list[str]) -> int:
    manifest: Path | None = None
    write_path: Path | None = None
    shard: tuple[int, int] | None = None
    one_mode = False
    one_pkg: str | None = None
    one_target: str | None = None
    workers_arg: int | None = None
    test_threads_arg: int | None = None
    packages_arg: list[str] | None = None
    targets_arg: dict[str, list[str]] | None = None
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
        elif arg == "--shard":
            try:
                shard = parse_shard(argv[i + 1] if i + 1 < len(argv) else "")
            except ValueError as exc:
                sys.stderr.write(f"par-test: {exc}\n")
                return 2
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
        elif arg == "--targets" and i + 1 < len(argv):
            raw_tgts = json.loads(argv[i + 1])
            targets_arg = {str(k): [str(t) for t in v] for k, v in raw_tgts.items()} if raw_tgts else None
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
        binaries = discover_binaries(packages_arg, targets_arg)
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
        return run_one(manifest, one_pkg, one_target, libtest_args, test_threads_arg, shard)

    all_binaries = load_manifest(manifest) if manifest is not None else discover_binaries(packages_arg, targets_arg)
    invariants_entry = next(
        (b for b in all_binaries if b.get("invariants_only") or b.get("label") == INVARIANT_LABEL), None
    )
    binaries = filter_binaries(
        [b for b in all_binaries if not b.get("invariants_only")],
        packages_arg,
        targets_arg,
    )
    include_docs = "--ignored" not in libtest_args
    workers = workers_arg if workers_arg is not None else max(1, os.cpu_count() or 1)
    run_args = list(libtest_args)
    if test_threads_arg is not None and not any(
        a == "--test-threads" or a.startswith("--test-threads=") for a in run_args
    ):
        run_args.extend(["--test-threads", str(test_threads_arg)])

    work_items = build_work_items(
        binaries,
        libtest_args,
        run_args,
        shard,
        workers,
        test_threads_arg,
        include_docs,
        packages_arg,
        invariants_entry,
        INVARIANT_LABEL,
    )
    results, wall = execute_work_items(
        work_items,
        workers,
        test_threads_arg,
        packages_arg,
        INVARIANT_LABEL,
        run_binary,
        run_doctests,
        run_workspace_invariants,
    )
    return _print_results(results, wall)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
