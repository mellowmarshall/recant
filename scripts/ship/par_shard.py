from __future__ import annotations

import os
import subprocess
from pathlib import Path

from test_weights import infer_tier, test_weight


def parse_shard(value: str) -> tuple[int, int]:
    try:
        index, count = map(int, value.split("/"))
    except ValueError as exc:
        raise ValueError("--shard requires K/N with 0 <= K < N") from exc
    if not 0 <= index < count:
        raise ValueError("--shard requires K/N with 0 <= K < N")
    return index, count


_LIST_CACHE: dict[tuple[str, int, int, int, tuple[str, ...]], list[str]] = {}


def list_binary_tests(entry: dict[str, object], args: list[str]) -> list[str]:
    exe = str(entry["exe"])
    try:
        st = os.stat(exe)
        cache_key: tuple[str, int, int, int, tuple[str, ...]] | None = (
            exe,
            st.st_ino,
            st.st_mtime_ns,
            st.st_size,
            tuple(args),
        )
    except OSError:
        cache_key = None
    if cache_key is not None and cache_key in _LIST_CACHE:
        return list(_LIST_CACHE[cache_key])
    cwd = Path(str(entry["cwd"]))
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(cwd)
    proc = subprocess.run(
        [exe, "--list", *args],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        check=True,
    )
    res = sorted(line[:-6] for line in proc.stdout.splitlines() if line.endswith(": test"))
    if cache_key is not None:
        _LIST_CACHE[cache_key] = res
    return list(res)


_IGNORED_CACHE: dict[tuple[str, int, int, int], set[str]] = {}


def list_ignored_tests(entry: dict[str, object]) -> set[str]:
    """Return the set of #[ignore] tests in `entry`, cached by (exe, ino, mtime, size)."""
    exe = str(entry["exe"])
    try:
        st = os.stat(exe)
        cache_key: tuple[str, int, int, int] | None = (exe, st.st_ino, st.st_mtime_ns, st.st_size)
    except OSError:
        cache_key = None
    if cache_key is not None and cache_key in _IGNORED_CACHE:
        return set(_IGNORED_CACHE[cache_key])
    cwd = Path(str(entry["cwd"]))
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(cwd)
    proc = subprocess.run(
        [exe, "--list", "--ignored"],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return set()
    res = {line[:-6] for line in proc.stdout.splitlines() if line.endswith(": test")}
    if cache_key is not None:
        _IGNORED_CACHE[cache_key] = res
    return set(res)


def shard_tests(
    binaries: list[dict[str, object]],
    args: list[str],
    shard: tuple[int, int],
) -> dict[str, list[str]]:
    """Deterministically partition tests across N shards via global weighted LPT."""
    index, count = shard
    tier = infer_tier(args)
    ordered_bins = sorted(binaries, key=lambda b: str(b["label"]))
    selected: dict[str, list[str]] = {str(b["label"]): [] for b in ordered_bins}
    all_items: list[tuple[float, str, str]] = []
    singles: list[tuple[float, str, str]] = []

    for entry in ordered_bins:
        label = str(entry["label"])
        tests = list_binary_tests(entry, args)
        ignored = list_ignored_tests(entry) if tier == "tier1" else set()
        if len(tests) == 1:
            w = 0.0 if tests[0] in ignored else test_weight(tier, label, tests[0])
            singles.append((w, label, tests[0]))
        else:
            for name in tests:
                # Ignored tests execute in 0.0s during Tier 1; giving them weight 0.0
                # prevents skipped Tier 2/3 tests from skewing real Tier 1 LPT balance.
                w = 0.0 if name in ignored else test_weight(tier, label, name)
                all_items.append((w, label, name))

    loads = [0.0] * count
    assigned = [0] * count

    # Balance single-test binaries first by LPT (breaking equal-weight ties,
    # including 0.0s ignored tests, by fewest assigned items -> exact round-robin).
    singles.sort(key=lambda item: (-item[0], item[1], item[2]))
    for weight, label, name in singles:
        best = min(range(count), key=lambda k: (loads[k], assigned[k], k))
        loads[best] += weight
        assigned[best] += 1
        if best == index:
            selected[label].append(name)

    # Assign multi-test items via global LPT across all binaries so heavy tests
    # and modules spread evenly across shards rather than colliding by modulo.
    all_items.sort(key=lambda item: (-item[0], item[1], item[2]))
    for weight, label, name in all_items:
        best = min(range(count), key=lambda k: (loads[k], assigned[k], k))
        loads[best] += weight
        assigned[best] += 1
        if best == index:
            selected[label].append(name)

    for label in selected:
        selected[label].sort()
    return selected


def weighted_chunk_groups(
    names: list[str],
    args: list[str],
    chunks: int,
    label: str = "",
    ignored: set[str] | None = None,
) -> list[tuple[float, list[str]]]:
    """Partition `names` into up to `chunks` LPT-balanced groups, heaviest first.

    Pure Longest Processing Time (LPT) places the heaviest stragglers into
    separate earliest chunks while balancing remaining lighter tests evenly so
    no chunk gets starved behind 1-test stragglers.
    """
    if not names:
        return []
    tier = infer_tier(args)
    ign = ignored or set()
    weighted = sorted(
        (((0.0 if (tier == "tier1" and name in ign) else test_weight(tier, label, name)), name) for name in names),
        key=lambda item: (-item[0], item[1]),
    )
    if chunks <= 1 or len(names) <= 1:
        total = sum(w for w, _ in weighted)
        return [(total, list(names))]

    n_chunks = min(chunks, len(weighted))
    bins: list[list[str]] = [[] for _ in range(n_chunks)]
    bin_loads = [0.0] * n_chunks
    for w, name in weighted:
        best = min(range(n_chunks), key=lambda k: (bin_loads[k], k))
        bins[best].append(name)
        bin_loads[best] += w

    out_groups = [(load, sorted(grp)) for load, grp in zip(bin_loads, bins) if grp]
    out_groups.sort(key=lambda item: (-item[0], item[1][0]))
    return out_groups


def shard_commands(
    names: list[str],
    args: list[str],
    threads: int,
    chunks: int = 1,
    label: str = "",
) -> list[list[str]]:
    """Build libtest command argument vectors for weighted LPT chunks."""
    return [cmd for _, cmd in shard_weighted_commands(names, args, threads, chunks=chunks, label=label)]


def shard_weighted_commands(
    names: list[str],
    args: list[str],
    threads: int,
    chunks: int = 1,
    label: str = "",
    ignored: set[str] | None = None,
) -> list[tuple[float, list[str]]]:
    """Return [(estimated_weight, libtest_cmd_args), ...] ordered heaviest-first."""
    if not names:
        return []
    prefix = (["--ignored"] if "--ignored" in args else []) + ["--exact", "--test-threads", str(threads)]
    groups = weighted_chunk_groups(names, args, chunks, label=label, ignored=ignored)
    tier = infer_tier(args)
    ign = ignored or set()
    out: list[tuple[float, list[str]]] = []
    for _group_weight, group in groups:
        chunk: list[str] = []
        chunk_w = 0.0
        size = 0
        for name in group:
            length = len(os.fsencode(name)) + 1
            if chunk and size + length > 512 * 1024:
                out.append((chunk_w, prefix + chunk))
                chunk = []
                chunk_w = 0.0
                size = 0
            chunk.append(name)
            chunk_w += 0.0 if (tier == "tier1" and name in ign) else test_weight(tier, label, name)
            size += length
        if chunk:
            out.append((chunk_w, prefix + chunk))
    if chunks > 1 and len(out) > 1:
        out.sort(key=lambda item: (-item[0], item[1][-1]))
    return out
