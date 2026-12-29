from __future__ import annotations

import os
import subprocess
from dataclasses import asdict, dataclass


@dataclass(frozen=True)
class HostTelemetry:
    hostname: str
    nproc: int
    load_1m: float
    load_5m: float
    load_15m: float
    load_ratio: float
    mem_total_gb: float
    mem_avail_gb: float
    gpu_name: str
    gpu_vram_used_mb: int
    gpu_vram_total_mb: int
    gpu_util_pct: int
    gpu_other_procs: int
    gpu_allowed: bool
    recommended_workers: int

    def to_dict(self) -> dict[str, object]:
        return asdict(self)


def _read_meminfo_gb() -> tuple[float, float]:
    total_kb = 0.0
    avail_kb = 0.0
    with open("/proc/meminfo", encoding="utf-8") as fh:
        for line in fh:
            if line.startswith("MemTotal:"):
                total_kb = float(line.split()[1])
            elif line.startswith("MemAvailable:"):
                avail_kb = float(line.split()[1])
    return total_kb / (1024.0 * 1024.0), avail_kb / (1024.0 * 1024.0)


def _read_gpu() -> tuple[str, int, int, int, int]:
    try:
        out = subprocess.run(
            [
                "nvidia-smi",
                "--query-gpu=name,memory.used,memory.total,utilization.gpu",
                "--format=csv,noheader,nounits",
            ],
            capture_output=True,
            text=True,
            timeout=5,
            check=True,
        ).stdout.strip()
        parts = [p.strip() for p in out.splitlines()[0].split(",")]
        name = parts[0]
        used_mb = int(float(parts[1]))
        total_mb = int(float(parts[2]))
        util_pct = int(float(parts[3]))
    except (OSError, subprocess.SubprocessError, IndexError, ValueError):
        return "none", 0, 0, 0, 0

    try:
        pout = subprocess.run(
            [
                "nvidia-smi",
                "--query-compute-apps=pid,used_memory",
                "--format=csv,noheader,nounits",
            ],
            capture_output=True,
            text=True,
            timeout=5,
            check=True,
        ).stdout.strip()
        other = len([ln for ln in pout.splitlines() if ln.strip()])
    except (OSError, subprocess.SubprocessError):
        other = 0
    return name, used_mb, total_mb, util_pct, other


def safe_worker_count(
    nproc: int, load_1m: float, sibling_active: bool = True, max_cap: int = 4
) -> int:
    headroom = int(max(1.0, 0.75 * float(nproc) - load_1m))
    cap = max_cap if sibling_active else min(max_cap * 2, max(1, nproc // 2))
    return max(1, min(cap, headroom))


def check_host_load(sibling_active: bool = True) -> HostTelemetry:
    hostname = os.uname().nodename
    nproc = os.cpu_count() or 1
    load_1m, load_5m, load_15m = os.getloadavg()
    mem_total_gb, mem_avail_gb = _read_meminfo_gb()
    gpu_name, used_mb, total_mb, util_pct, other_procs = _read_gpu()
    vram_frac = (used_mb / total_mb) if total_mb > 0 else 1.0
    gpu_allowed = (
        gpu_name != "none"
        and total_mb > 0
        and other_procs == 0
        and util_pct < 25
        and vram_frac < 0.35
    )
    workers = safe_worker_count(nproc, load_1m, sibling_active=sibling_active)
    return HostTelemetry(
        hostname=hostname,
        nproc=nproc,
        load_1m=round(load_1m, 3),
        load_5m=round(load_5m, 3),
        load_15m=round(load_15m, 3),
        load_ratio=round(load_1m / float(nproc), 3),
        mem_total_gb=round(mem_total_gb, 3),
        mem_avail_gb=round(mem_avail_gb, 3),
        gpu_name=gpu_name,
        gpu_vram_used_mb=used_mb,
        gpu_vram_total_mb=total_mb,
        gpu_util_pct=util_pct,
        gpu_other_procs=other_procs,
        gpu_allowed=gpu_allowed,
        recommended_workers=workers,
    )
