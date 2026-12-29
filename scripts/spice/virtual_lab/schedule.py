import json
import os
import threading
import traceback
from concurrent.futures import ThreadPoolExecutor

import numpy as np


def available_gb():
    with open("/proc/meminfo") as info:
        for line in info:
            if line.startswith("MemAvailable"):
                return int(line.split()[1]) / 1048576
    return 0.0


def allowed_workers(load, limit):
    if load < 8:
        return min(3, limit)
    if load < 10:
        return min(2, limit)
    return 1


class Governor:
    def __init__(self, limit=3, floor_gb=12.0):
        self.limit, self.floor_gb = limit, floor_gb
        self.active, self.lock, self.wake = 0, threading.Lock(), threading.Event()

    def __enter__(self):
        while True:
            with self.lock:
                load = os.getloadavg()[0]
                if (
                    self.active < allowed_workers(load, self.limit)
                    and available_gb() > self.floor_gb
                ):
                    self.active += 1
                    return self
            self.wake.wait(5)
            self.wake.clear()

    def __exit__(self, *_):
        with self.lock:
            self.active -= 1
        self.wake.set()


def clean(value):
    if isinstance(value, dict):
        return {k: clean(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [clean(v) for v in value]
    if isinstance(value, np.generic):
        return clean(value.item())
    if isinstance(value, float) and not np.isfinite(value):
        return None
    return value


def store(paths, result):
    (paths.out / f"{result['tag']}.json").write_text(
        json.dumps(clean(result), indent=1)
    )


def load(paths, tag):
    path = paths.out / f"{tag}.json"
    return json.loads(path.read_text()) if path.exists() else None


def run_all(paths, cases, worker, limit=3):
    governor = Governor(limit)

    def one(case):
        done = load(paths, case.tag)
        defaults = clean(type(case)(case.tag).record())
        if (
            done
            and "error" not in done
            and {**defaults, **done["case"]} == clean(case.record())
        ):
            return done
        with governor:
            try:
                result = worker(case)
            except Exception as error:
                traceback.print_exc()
                result = {
                    "tag": case.tag,
                    "case": case.record(),
                    "passed": False,
                    "error": f"{type(error).__name__}: {str(error)[-400:]}",
                }
        store(paths, result)
        print(brief(result), flush=True)
        return result

    with ThreadPoolExecutor(limit) as pool:
        return {r["tag"]: r for r in pool.map(one, cases)}


def brief(result):
    if "error" in result:
        return f"RUN_ERROR {result['tag']}: {result['error'][:300]}"
    energy, steady, logic = (result.get(k) or {} for k in ("energy", "steady", "logic"))
    fields = {
        "ok": result.get("passed"),
        "f": result.get("freq_MHz"),
        "slips": result.get("slips"),
        "E": energy.get("E_bat_fJ"),
        "res%": energy.get("residual_pct"),
        "gap": [result.get("gap_min_deg"), result.get("gap_max_deg")],
        "perr": result.get("phase_error_deg"),
        "werr": logic.get("word_errors"),
        "bad": logic.get("bad_rails"),
        "worst": logic.get("worst_rail_mV"),
        "pad": [steady.get("pad_min_mV"), steady.get("pad_max_mV")],
        "wall": result.get("meta", {}).get("wall_s"),
    }

    def show(v):
        if isinstance(v, float):
            return f"{v:.4g}"
        return (
            "[" + ",".join(show(x) for x in v) + "]" if isinstance(v, list) else str(v)
        )

    return f"DONE {result['tag']} " + " ".join(
        f"{k}={show(v)}" for k, v in fields.items()
    )
