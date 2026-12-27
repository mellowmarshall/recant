"""Weighted LPT scheduling and parallel execution helpers for `par-test.py`."""

from __future__ import annotations

import concurrent.futures
import os
import signal
import sys
import time
from pathlib import Path
from typing import Callable

from par_process import WAIT_SLICE_SECS, _Runner
from par_shard import list_binary_tests, list_ignored_tests, shard_tests, shard_weighted_commands
from test_weights import infer_tier, test_weight

# Legacy tie-breaker priority for unweighted binaries (global LPT duration
# weights from `test_weights` take precedence for all measured targets).
PRIORITY: dict[str, int] = {
    "recant-meter-budgets::invariants": 0,
    "recant-smt::certs": 1,
    "recant-smt::certs_backend": 2,
    "recant-lift::lift": 3,
    "recant-cli::cli": 4,
    "recant-cli::cli_selfhost": 5,
    "recant-cli::cli_stdlib": 6,
    "recant-cli::cli_bindgen_cgen": 7,
    "recant-cli::cli_prove": 8,
    "recant-mir::mir": 9,
    "recant-layout::recant_layout": 10,
    "recant-engine::engine": 11,
    "recant-core-model::model": 12,
    "recant-smt::backend_audit": 13,
    "recant-backend::backend": 14,
    "recant-workloads::workloads": 15,
}

# Binaries with cheap per-process startup where 2 LPT chunks overlap cleanly
# without multiplying expensive `Once` LLVM-IR / solver fixture setup or RAM.
# Heavy `Once` / stage-1-lock binaries (`recant-smt::certs*`, `recant-lift::lift`,
# `recant-cli::cli_selfhost`) stay in 1 process per shard and parallelize via
# `--test-threads` sharing one cache.
SPLIT_BINARIES: frozenset[str] = frozenset({
    "recant-cli::cli",
    "recant-cli::cli_stdlib",
})
NO_CHUNK_PREFIXES: tuple[str, ...] = ("recant-smt::", "recant-lift::")
NO_CHUNK_LABELS: frozenset[str] = frozenset({
    "recant-cli::cli_selfhost",
    "recant-meter-budgets::invariants",
})
SPLIT_WEIGHT_THRESHOLD_SECS = 20.0
MAX_SPLIT_CHUNKS = 2

RunResult = tuple[str, int, float, str, str, bool]


def chunk_count(label: str, workers: int, total_weight: float = 0.0, test_count: int = 0) -> int:
    if workers <= 1 or (test_count and test_count <= 1):
        return 1
    if label.startswith(NO_CHUNK_PREFIXES) or label in NO_CHUNK_LABELS:
        return 1
    if label in SPLIT_BINARIES or total_weight >= SPLIT_WEIGHT_THRESHOLD_SECS:
        return min(workers, MAX_SPLIT_CHUNKS)
    return 1


def schedule_order(binaries: list[dict[str, object]]) -> list[dict[str, object]]:
    def key(entry: dict[str, object]) -> tuple[int, int, str]:
        label = str(entry["label"])
        try:
            size = -os.path.getsize(str(entry["exe"]))
        except OSError:
            size = 0
        return (PRIORITY.get(label, 100), size, label)

    return sorted(binaries, key=key)


def filter_binaries(
    binaries: list[dict[str, object]],
    packages: list[str] | None,
    targets: dict[str, list[str]] | None,
) -> list[dict[str, object]]:
    out = binaries
    if packages:
        pkg_set = set(packages)
        out = [b for b in out if str(b.get("pkg")) in pkg_set]
    if targets:
        filtered = []
        for b in out:
            pkg = str(b.get("pkg"))
            allowed = targets.get(pkg)
            if allowed is None or str(b.get("target")) in allowed:
                filtered.append(b)
        out = filtered
    return out


def build_work_items(
    binaries: list[dict[str, object]],
    libtest_args: list[str],
    run_args: list[str],
    shard: tuple[int, int] | None,
    workers: int,
    test_threads: int | None,
    include_docs: bool,
    packages_arg: list[str] | None,
    invariants_entry: dict[str, object] | None,
    invariant_label: str,
) -> list[tuple[float, int, str, str, object]]:
    """Build global LPT work queue: (weight, priority, label, kind, payload)."""
    ordered = schedule_order(binaries)
    tier = infer_tier(libtest_args)
    selections = shard_tests(binaries, libtest_args, shard) if shard is not None else None
    work_items: list[tuple[float, int, str, str, object]] = []

    for entry in ordered:
        label = str(entry["label"])
        prio = PRIORITY.get(label, 100)
        if selections is None:
            if workers > 1 and label in SPLIT_BINARIES:
                names = list_binary_tests(entry, libtest_args)
                ign = list_ignored_tests(entry) if tier == "tier1" else set()
                total_w = sum(0.0 if n in ign else test_weight(tier, label, n) for n in names)
                n_chunks = chunk_count(label, workers, total_w, len(names))
                if n_chunks > 1:
                    wcmds = shard_weighted_commands(
                        names, libtest_args, test_threads or 1, chunks=n_chunks, label=label, ignored=ign
                    )
                    for idx, (cw, cmd) in enumerate(wcmds):
                        clbl = f"{label}[{idx + 1}/{len(wcmds)}]" if len(wcmds) > 1 else label
                        work_items.append((cw, prio, clbl, "bin", (entry, cmd)))
                    continue
            est_w = max(0.0, float(100 - prio)) if prio < 100 else 0.0
            if label == invariant_label and include_docs:
                est_w = max(est_w, 200.0)
            work_items.append((est_w, prio, label, "bin", (entry, run_args)))
        else:
            names = selections[label]
            ign = list_ignored_tests(entry) if (tier == "tier1" and names) else set()
            total_w = sum(0.0 if n in ign else test_weight(tier, label, n) for n in names)
            n_chunks = chunk_count(label, workers, total_w, len(names))
            wcmds = shard_weighted_commands(
                names, libtest_args, test_threads or 1, chunks=n_chunks, label=label, ignored=ign
            )
            for idx, (cw, cmd) in enumerate(wcmds):
                clbl = f"{label}[{idx + 1}/{len(wcmds)}]" if len(wcmds) > 1 else label
                item_w = max(cw, 200.0) if (label == invariant_label and include_docs) else cw
                work_items.append((item_w, prio, clbl, "bin", (entry, cmd)))

    invariants_already_selected = any(str(b.get("label")) == invariant_label for b in binaries)
    if include_docs and (shard is None or shard[0] == 0):
        work_items.append((6.0, 50, "workspace::doc", "doc", None))
    if include_docs and (shard is None or shard[0] == shard[1] - 1):
        if packages_arg and not invariants_already_selected:
            # Start fast workspace invariants at t=0 on shard 1 so tier/budget
            # regressions fail in ~2s instead of waiting behind heavy binaries.
            work_items.append((200.0, 0, invariant_label, "inv", invariants_entry))

    work_items.sort(key=lambda item: (-item[0], item[1], item[2]))
    return work_items


def execute_work_items(
    work_items: list[tuple[float, int, str, str, object]],
    workers: int,
    test_threads: int | None,
    packages_arg: list[str] | None,
    invariant_label: str,
    run_binary_fn: Callable[[_Runner, str, str, Path, list[str]], RunResult],
    run_doctests_fn: Callable[[_Runner, list[str] | None], RunResult],
    run_invariants_fn: Callable[[_Runner, int | None], RunResult],
) -> tuple[list[tuple[str, int, float, str, str]], float]:
    t_run0 = time.monotonic()
    results: list[tuple[str, int, float, str, str]] = []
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
            futures: list[concurrent.futures.Future[RunResult]] = []
            for _cw, _prio, chunk_label, kind, payload in work_items:
                if kind == "doc":
                    futures.append(pool.submit(run_doctests_fn, runner, packages_arg))
                elif kind == "inv":
                    if payload is not None:
                        inv_entry = payload
                        futures.append(
                            pool.submit(
                                run_binary_fn,
                                runner,
                                invariant_label,
                                str(inv_entry["exe"]),
                                Path(str(inv_entry["cwd"])),
                                ["--test-threads", str(test_threads or 1)],
                            )
                        )
                    else:
                        futures.append(pool.submit(run_invariants_fn, runner, test_threads))
                else:
                    entry, command = payload
                    futures.append(
                        pool.submit(
                            run_binary_fn,
                            runner,
                            chunk_label,
                            str(entry["exe"]),
                            Path(str(entry["cwd"])),
                            command,
                        )
                    )

            pending = set(futures)
            while pending:
                done, pending = concurrent.futures.wait(
                    pending, timeout=WAIT_SLICE_SECS, return_when=concurrent.futures.FIRST_COMPLETED
                )
                for fut in done:
                    label, rc, elapsed, out, err, was_aborted = fut.result()
                    if was_aborted:
                        continue
                    results.append((label, rc, elapsed, out, err))
                    if rc != 0:
                        runner.abort_all()
    finally:
        signal.signal(signal.SIGTERM, prev_term)
        signal.signal(signal.SIGINT, prev_int)
    return results, time.monotonic() - t_run0
