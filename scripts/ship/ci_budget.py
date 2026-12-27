#!/usr/bin/env python3
"""Load-aware adaptive 2..N worker and build-job budgeting for recant CI (#2632).

Honors host-provided `SHIP_QUEUE_CI_WORKERS` from ship-queue / marscode when
present; otherwise scales test concurrency across `2..N` via smooth fair-share
CPU headroom (blending 1-minute load average with instantaneous runnable tasks
so finished builds never starve test phases while active contention backs off
immediately) and available memory, and bounds Cargo build concurrency
(`build_jobs` / `CARGO_BUILD_JOBS`) by available RAM so parallel `rustc` +
`rust-lld` links never OOM memory-constrained hosts.
"""

from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path

MAX_WORKERS = 64
MB_PER_WORKER = 512
RESERVE_BUILD_MB = 2048
MB_PER_BUILD_JOB = 1280


def read_avail_mem_mb(meminfo_path: Path = Path("/proc/meminfo")) -> int | None:
    """Return available host memory in MiB from /proc/meminfo, or None."""
    try:
        text = meminfo_path.read_text(encoding="utf-8")
    except OSError:
        return None
    fallback: int | None = None
    for line in text.splitlines():
        if line.startswith("MemAvailable:"):
            parts = line.split()
            if len(parts) >= 2 and parts[1].isdigit():
                return int(parts[1]) // 1024
        elif line.startswith("MemFree:"):
            parts = line.split()
            if len(parts) >= 2 and parts[1].isdigit():
                fallback = int(parts[1]) // 1024
    return fallback


def read_runnable_other(loadavg_path: Path = Path("/proc/loadavg")) -> int | None:
    """Return instantaneous runnable tasks excluding this process, or None."""
    try:
        parts = loadavg_path.read_text(encoding="utf-8").split()
        if len(parts) >= 4 and "/" in parts[3]:
            running = int(parts[3].split("/", 1)[0])
            return max(0, running - 1)
    except (OSError, ValueError):
        return None
    return None


def parse_positive_int(raw: str | None) -> int | None:
    if not raw:
        return None
    stripped = raw.strip()
    if not stripped.isdigit():
        return None
    val = int(stripped)
    return min(MAX_WORKERS, val) if val >= 1 else None


def compute_total_budget(
    cores: int,
    load1: float | None,
    avail_mem_mb: int | None,
    env_workers: str | None = None,
    runnable_other: int | None = None,
    env_cores: str | None = None,
) -> tuple[int, str]:
    """Return (total_budget, source) bounded to [min(2, cores), min(cores, MAX_WORKERS)]."""
    cap = max(1, min(cores, MAX_WORKERS))
    floor = min(2, cap)

    mem_cap = cap
    if avail_mem_mb is not None and avail_mem_mb > 0:
        mem_cap = max(floor, avail_mem_mb // MB_PER_WORKER)

    # Prefer `SHIP_QUEUE_CI_CORES` (total load-adjusted CPU core budget from
    # ship-queue) over `SHIP_QUEUE_CI_WORKERS` (per-phase suite worker count).
    provided_cores = parse_positive_int(env_cores)
    if provided_cores is not None:
        return max(floor, min(cap, mem_cap, provided_cores)), "env:SHIP_QUEUE_CI_CORES"

    provided_workers = parse_positive_int(env_workers)
    if provided_workers is not None:
        return max(floor, min(cap, mem_cap, provided_workers)), "env:SHIP_QUEUE_CI_WORKERS"

    eff_load: float | None = None
    if load1 is not None and load1 >= 0.0:
        if runnable_other is not None and runnable_other >= 0:
            eff_load = 0.4 * load1 + 0.6 * float(runnable_other)
        else:
            eff_load = load1
    elif runnable_other is not None and runnable_other >= 0:
        eff_load = float(runnable_other)

    headroom = cap
    if eff_load is not None:
        # Smooth fair-share scaling: C / (1 + eff_load / C).
        # Idle -> C; 50% load -> 0.67*C; 100% load -> 0.50*C; extreme overload -> floor.
        headroom = max(floor, int(round(cap / (1.0 + eff_load / cap))))

    total = max(floor, min(cap, headroom, mem_cap))
    return total, "load-aware"


def compute_build_jobs(
    cores: int,
    total_budget: int,
    avail_mem_mb: int | None,
) -> int:
    """Bound Cargo `-j` / `CARGO_BUILD_JOBS` so parallel rustc+lld links never OOM."""
    cap = max(1, min(cores, total_budget, MAX_WORKERS))
    floor = min(2, cap)
    if avail_mem_mb is None or avail_mem_mb <= 0:
        return cap
    usable = max(0, avail_mem_mb - RESERVE_BUILD_MB)
    mem_cap = max(floor, usable // MB_PER_BUILD_JOB)
    return max(floor, min(cap, mem_cap))


def allocate_tiers(
    total_budget: int,
    overlap_t2_t3: bool,
    build_jobs: int | None = None,
    overlap_t1_t2: bool = False,
) -> dict[str, int]:
    """Partition total_budget across Tier 1 (2 shards) and Tier 2/3 (2 or 4 shards)."""
    total = max(1, total_budget)

    def _tier1_split(shard_budget: int) -> tuple[int, int]:
        if shard_budget >= 12:
            return min(8, shard_budget // 4), 4
        if shard_budget >= 9:
            return min(6, shard_budget // 3), 3
        if shard_budget >= 8:
            return 2, 4
        if shard_budget >= 6:
            return 2, 3
        if shard_budget >= 4:
            return 2, 2
        return shard_budget, 1

    if overlap_t1_t2 and not overlap_t2_t3:
        # 4 concurrent shards (tier1-0, tier1-1, tier2-0, tier2-1) when Tier 3
        # is not selected (#2668): give single-threaded Tier 2 long poles 1..3
        # workers per shard and all remaining budget to Tier 1.
        if total >= 22:
            t2_shard_budget = 3
        elif total >= 12:
            t2_shard_budget = 2
        else:
            t2_shard_budget = 1
        t2_workers = t2_shard_budget
        t2_threads = 1
        t1_total = max(2, total - 2 * t2_shard_budget) if total >= 4 else max(1, total - t2_shard_budget)
        t1_shard_budget = max(1, t1_total // 2) if total >= 4 else 1
        t1_workers, t1_threads = _tier1_split(t1_shard_budget)
        t1_helpers = min(3, max(2, t1_threads)) if total >= 4 else 2
        t3_shard_budget = max(1, total // 2) if total >= 2 else 1
    else:
        # Tier 1: 2 parallel shards. Give heavy unchunked `Once` binaries (`certs`)
        # 3..4 threads so they finish quickly in 1 process while scaling concurrent
        # binary workers from 2..8 across host size without multiplying process RSS.
        t1_shard_budget = max(1, total // 2) if total >= 2 else 1
        t1_workers, t1_threads = _tier1_split(t1_shard_budget)
        t1_helpers = min(3, max(2, t1_threads)) if total >= 4 else 2

        if overlap_t2_t3:
            # 4 concurrent shards (tier2-0, tier2-1, tier3-0, tier3-1).
            # Tier 2 long poles (selfhost_emit, cost_pisa, cgen) are single-threaded
            # tests split into dedicated chunks: give Tier 2 1..3 parallel 1-thread
            # workers per shard so every long pole starts at t=0, and give all
            # remaining headroom to Tier 3 solver tracks.
            if total >= 14:
                t2_shard_budget = 3
            elif total >= 6:
                t2_shard_budget = 2
            else:
                t2_shard_budget = 1
            t2_workers = t2_shard_budget
            t2_threads = 1
            t3_total = max(2, total - 2 * t2_shard_budget) if total >= 4 else max(1, total - t2_shard_budget)
            t3_shard_budget = max(1, t3_total // 2)
        else:
            t2_shard_budget = max(1, total // 2) if total >= 2 else 1
            t3_shard_budget = max(1, total // 2) if total >= 2 else 1
            t2_workers = min(4, max(1, t2_shard_budget))
            t2_threads = max(1, t2_shard_budget // t2_workers)

    return {
        "total_budget": total,
        "build_jobs": build_jobs if build_jobs is not None else total,
        "t1_shard_budget": t1_shard_budget,
        "t1_workers": t1_workers,
        "t1_threads": t1_threads,
        "t1_helpers": t1_helpers,
        "t2_shard_budget": t2_shard_budget,
        "t2_workers": t2_workers,
        "t2_threads": t2_threads,
        "t3_shard_budget": t3_shard_budget,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Compute load-aware CI worker budgets.")
    parser.add_argument("--overlap-t2-t3", action="store_true", help="Split budget across overlapped Tier 2 + Tier 3.")
    parser.add_argument("--overlap-t1-t2", action="store_true", help="Split budget across overlapped Tier 1 + Tier 2.")
    parser.add_argument("--cores", type=int, default=None, help="Override CPU count (for testing).")
    parser.add_argument("--load1", type=float, default=None, help="Override 1-min load average (for testing).")
    parser.add_argument("--avail-mem-mb", type=int, default=None, help="Override available memory in MiB.")
    args = parser.parse_args(argv)

    cores = args.cores if args.cores is not None else max(1, os.cpu_count() or 4)
    if args.load1 is not None:
        load1: float | None = args.load1
        runnable: int | None = None
    else:
        try:
            load1 = os.getloadavg()[0]
        except OSError:
            load1 = None
        runnable = read_runnable_other()
    avail_mem = args.avail_mem_mb if args.avail_mem_mb is not None else read_avail_mem_mb()
    env_cores = os.environ.get("SHIP_QUEUE_CI_CORES")
    env_workers = os.environ.get("SHIP_QUEUE_CI_WORKERS")

    total, source = compute_total_budget(
        cores, load1, avail_mem, env_workers, runnable_other=runnable, env_cores=env_cores
    )
    build_jobs = compute_build_jobs(cores, total, avail_mem)
    alloc = allocate_tiers(
        total,
        overlap_t2_t3=args.overlap_t2_t3,
        build_jobs=build_jobs,
        overlap_t1_t2=args.overlap_t1_t2,
    )

    load_str = f"{load1:.2f}" if load1 is not None else "n/a"
    run_str = str(runnable) if runnable is not None else "n/a"
    mem_str = str(avail_mem) if avail_mem is not None else "n/a"
    sys.stderr.write(
        f"ci-budget: total={total} build_jobs={build_jobs} ({source}; cores={cores} load1={load_str} "
        f"runnable={run_str} avail_mb={mem_str} overlap_t2_t3={int(args.overlap_t2_t3)} "
        f"overlap_t1_t2={int(args.overlap_t1_t2)}) "
        f"t1={alloc['t1_workers']}x{alloc['t1_threads']} "
        f"t2={alloc['t2_workers']}x{alloc['t2_threads']} "
        f"t3_threads={alloc['t3_shard_budget']}\n"
    )
    for k, v in alloc.items():
        sys.stdout.write(f"{k}={v}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
