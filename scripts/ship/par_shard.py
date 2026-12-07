from __future__ import annotations

import os
import subprocess
from pathlib import Path


def parse_shard(value: str) -> tuple[int, int]:
    try:
        index, count = map(int, value.split("/"))
    except ValueError as exc:
        raise ValueError("--shard requires K/N with 0 <= K < N") from exc
    if not 0 <= index < count:
        raise ValueError("--shard requires K/N with 0 <= K < N")
    return index, count


def shard_tests(
    binaries: list[dict[str, object]], args: list[str], shard: tuple[int, int],
) -> dict[str, list[str]]:
    index, count = shard
    singles = 0
    selected = {}
    for entry in sorted(binaries, key=lambda b: str(b["label"])):
        cwd = Path(str(entry["cwd"]))
        env = os.environ.copy()
        env["CARGO_MANIFEST_DIR"] = str(cwd)
        proc = subprocess.run(
            [str(entry["exe"]), "--list", *args], cwd=cwd, env=env,
            capture_output=True, text=True, check=True,
        )
        tests = sorted(line[:-6] for line in proc.stdout.splitlines() if line.endswith(": test"))
        if len(tests) == 1:
            chosen = tests if singles % count == index else []
            singles += 1
        else:
            chosen = tests[index::count]
        selected[str(entry["label"])] = chosen
    return selected


def shard_commands(
    names: list[str], args: list[str], threads: int, chunks: int = 1,
) -> list[list[str]]:
    prefix = (["--ignored"] if "--ignored" in args else []) + ["--exact", "--test-threads", str(threads)]
    groups = [names[i::chunks] for i in range(chunks)] if chunks > 1 and len(names) > 1 else [names]
    out = []
    for group in groups:
        chunk = []
        size = 0
        for name in group:
            length = len(os.fsencode(name)) + 1
            if chunk and size + length > 512 * 1024:
                out.append(prefix + chunk)
                chunk = []
                size = 0
            chunk.append(name)
            size += length
        if chunk:
            out.append(prefix + chunk)
    return out
