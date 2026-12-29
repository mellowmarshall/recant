import ctypes as ct
from dataclasses import dataclass
import hashlib
import math
from pathlib import Path
import platform
import subprocess
import tempfile

import numpy as np

from extract import tables
from reference import crossing
from spice import digest


def kernel(root):
    source = Path(__file__).with_name("step.cpp")
    flags = [
        "g++",
        "-std=c++17",
        "-O3",
        "-fPIC",
        "-shared",
        "-Wall",
        "-Wextra",
        "-Werror",
    ]
    target = (
        platform.system(),
        platform.release(),
        platform.machine(),
        subprocess.check_output(["g++", "--version"]),
        subprocess.check_output(["g++", "-dumpmachine"]),
        flags,
        digest(source),
        digest(source.with_name("lut.hpp")),
    )
    key = hashlib.sha256(repr(target).encode()).hexdigest()
    library = root / f"step-{key}.so"
    if not library.exists():
        with tempfile.TemporaryDirectory(dir=root) as temp:
            output = Path(temp) / "step.so"
            subprocess.run([*flags, source, "-o", output], check=True)
            output.replace(library)
    march = ct.CDLL(str(library)).march
    floats = np.ctypeslib.ndpointer(dtype=np.float64, flags="C_CONTIGUOUS")
    ints = np.ctypeslib.ndpointer(dtype=np.int32, flags="C_CONTIGUOUS")
    march.argtypes = [
        ints,
        floats,
        floats,
        ints,
        floats,
        floats,
        floats,
        ct.c_double,
        floats,
        floats,
        ints,
    ]
    march.restype = ct.c_int
    return march


@dataclass
class Result:
    times: np.ndarray
    rails: np.ndarray
    ledger: dict
    closure: float
    shots: int
    iterations: int


class Simulator:
    def __init__(self, spice, cell, copies, tank, steps, intervals):
        if not 1 <= copies <= 512 or not 64 <= steps <= 2048:
            raise ValueError("copies must be 1..512 and steps must be 64..2048")
        self.cell, self.steps, self.tank = cell, steps, tank
        self.copies = copies
        self.n = cell.orbit * steps
        self.march = kernel(spice.cache)
        models = cell.models
        start, step, self.samples = tables(spice, models, intervals)
        self.grid = np.array([start, step])
        idx = {name: i for i, name in enumerate(cell.nodes)}
        self.fets = np.array(
            [
                [idx[g], idx[d], idx[s], int(m[0] == "p"), models.index(m)]
                for d, g, s, m in cell.fets
            ],
            dtype=np.int32,
        )
        self.caps = np.array(
            [[idx[a], idx[b], c] for a, b, c in cell.caps], dtype=float
        )
        self.r = np.array(cell.resistance, dtype=float)
        self.params = np.array(tank.values() if tank else [0.0])
        self.total = np.zeros(1, np.int32)

    def integrate(self, state, period):
        count = self.n + (self.steps // 5 if self.tank else 0)
        size = state.shape[1]
        trace = np.zeros((count + 2, size))
        trace[:2] = state
        trace[:, 1] = trace[:, 3] = self.cell.vdd
        if not self.tank:
            phase = np.arange(-1, count + 1)[:, None] * (2 * math.pi / self.steps)
            trace[:, 4:8] = (
                self.cell.vdd / 2 * (1 + np.sin(phase - np.arange(4) * math.pi / 2))
            )
        supply = np.empty((count, 6))
        shape = np.array(
            [
                size,
                bool(self.tank),
                self.copies,
                self.samples.shape[1],
                len(self.fets),
                len(self.caps),
                count,
            ],
            np.int32,
        )
        code = self.march(
            shape,
            self.grid,
            self.samples,
            self.fets,
            self.caps,
            self.r,
            self.params,
            period / self.steps,
            trace,
            supply,
            self.total,
        )
        if code == -1:
            raise ValueError(
                "voltage outside BSIM table, refine the time step or extend the sweep"
            )
        if code:
            raise RuntimeError(
                f"singular Jacobian or Newton did not converge at step {code}"
            )
        return trace, supply

    def returning(self, trace, period):
        if not self.tank:
            return trace[-2:].copy(), period
        edge = crossing(np.arange(len(trace)) - 1, trace[:, 4], self.cell.vdd / 2)
        edge = edge[abs(edge - self.n) < self.steps * 0.18]
        if len(edge) != 1:
            raise RuntimeError("lost autonomous phase lock")
        position = edge[0]
        k = int(position)
        weight = position - k
        end = trace[k : k + 2] * (1 - weight) + trace[k + 1 : k + 3] * weight
        return end, period * position / self.n

    def solve(self, tolerance=1e-5, limit=40):
        state = np.tile(self.cell.initial(), (2, 1))
        period = 1 / self.cell.hz
        self.total[0] = 0
        history = []
        for shot in range(1, limit + 1):
            trace, supply = self.integrate(state, period)
            end, next_period = self.returning(trace, period)
            closure = np.max(abs(trace[self.n : self.n + 2] - trace[:2]))
            if closure < tolerance:
                orbit = trace[2 : self.n + 2]
                rails = np.column_stack((orbit[:, 4:8], orbit[:, 12:]))
                ledger = self.energy(trace[1], orbit, supply[: self.n], period)
                return Result(
                    np.arange(1, self.n + 1) * (period / self.steps),
                    rails,
                    ledger,
                    closure,
                    shot,
                    int(self.total[0]),
                )
            if self.tank:
                residual = np.r_[
                    (end - state).ravel(), (next_period - period) * self.cell.hz
                ]
                history.append((residual, end, next_period))
                history = history[-5:]
                if len(history) > 1:
                    matrix = np.stack(
                        [r - residual for r, _, _ in history[:-1]], axis=1
                    )
                    coeff = np.linalg.lstsq(matrix, -residual, rcond=1e-6)[0]
                    if np.linalg.norm(coeff, 1) < 4:
                        for w, (_, other, t) in zip(coeff, history):
                            end = end + w * (other - history[-1][1])
                            next_period += w * (t - history[-1][2])
            state, period = end, next_period
        raise RuntimeError(
            f"PSS did not converge in {limit} shots, closure {closure:g} V"
        )

    def energy(self, initial, v, supply, period):
        def energy(power):
            return np.sum(power) * period / self.n

        p, s = v[:, 4:8], v[:, 12:16]
        tree = (p - s) / self.r
        dc, on, off, large, mos, cap = supply.mean(axis=0) * period * self.copies
        ledger = dict(
            core=dc + energy(s * tree),
            adiabatic=on,
            leakage=off,
            nonadiabatic=large,
            channel=on + off + large,
            mos_charge_work=mos,
            capacitor_work=cap,
            h_tree=energy(tree**2 * self.r),
            pilot=0.0,
            rf_coil=0.0,
            storage=0.0,
        )
        if self.tank:
            c, inductance, z, loss, gain, lock, amp = self.params

            def stored(state):
                return 0.5 * np.sum(
                    c * state[4:8] ** 2 + inductance * (state[8:12] / z) ** 2
                )

            y = v[:, 8:12]
            x = p - self.cell.vdd / 2
            cmd = (
                x * (loss + gain * (1 - (x * x + y * y) / amp**2))
                + lock * (np.roll(y, 1, axis=1) - x)
            ) / z
            ledger.update(
                storage=(stored(v[-1]) - stored(initial)) / self.cell.orbit,
                battery=dc + energy(self.cell.vdd * (np.maximum(cmd, 0) - 0.5 * y / z)),
                pilot=energy(self.cell.vdd * np.maximum(cmd, 0) - p * cmd),
                rf_coil=energy(loss * y * y / z),
            )
        else:
            ledger["battery"] = dc + energy(p * tree)
        return ledger
