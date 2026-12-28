import json
from math import pi

import numpy as np


def network_balance(ledger):
    loss = sum(ledger[k] for k in ("core", "pilot", "rf_coil", "h_tree", "storage"))
    if ledger["battery"] <= 0:
        raise ValueError("expected positive net delivered energy")
    return 100 * (ledger["battery"] - loss) / ledger["battery"]


def channel_gap(ledger):
    if ledger["channel"] <= 0 or ledger["core"] <= 0:
        raise ValueError("expected positive channel and port energies")
    return 100 * (ledger["core"] - ledger["channel"]) / ledger["core"]


def balance(ledger, reference=None):
    work = ledger["channel"] + ledger["mos_charge_work"] + ledger["capacitor_work"]
    gap = channel_gap(ledger)
    tellegen = 100 * (ledger["core"] - work) / ledger["core"]
    network = network_balance(ledger)
    checks = [abs(tellegen), abs(network)]
    metrics = {
        "network_residual_pct": network,
        "core_tellegen_pct": tellegen,
        "channel_to_port_gap_pct": gap,
        "ledger_basis": "BDF2 terminal work and tank storage",
    }
    if reference is not None:
        spice_gap = channel_gap(reference)
        channel_error = 100 * (ledger["channel"] / reference["channel"] - 1)
        checks.extend([abs(gap - spice_gap), abs(channel_error)])
        metrics.update(
            spice_channel_to_port_gap_pct=spice_gap,
            channel_err_pct=channel_error,
            channel_gap_delta_pct=gap - spice_gap,
            ledger_basis="maximum of network and core residuals, channel error and gap difference vs ngspice",
        )
    metrics["ledger_residual_pct"] = max(checks)
    return metrics


def fundamental(values, orbit):
    angle = -2j * pi * orbit * np.arange(1, len(values) + 1) / len(values)
    return 2 * np.exp(angle) @ values / len(values)


def words(cell, rails):
    peaks = (np.arange(cell.orbit) + 0.25) * len(rails) / cell.orbit
    index = np.rint(peaks).astype(int) - 1
    stage = [i + 8 for i, key in enumerate(cell.signals) if key.startswith("x0")]
    levels = rails[np.ix_(index, stage)].reshape(cell.orbit, -1, 2)
    values = np.argmax(levels, axis=2)
    target = np.eye(2)[values] * cell.vdd
    return values, float(1000 * np.max(abs(levels - target)))


def expected(cell):
    if cell.orbit == 12:
        accum = [0, 0, 0]
        for _ in range(12):
            yield [int(b) for x, a in zip([3, 1, 2], accum) for b in f"{x:02b}{a:04b}"]
            accum = [(accum[2] + 2) % 16, (accum[0] + 3) % 16, (accum[1] - 1) % 16]
    else:
        states = [list(map(int, f"{seed:03b}")) for seed in cell.seeds]
        for _ in range(cell.orbit):
            yield [bit for state in states for bit in state]
            for state in states:
                if state[0]:
                    state[1], state[2] = state[2], state[1]
                if state[1]:
                    state[0], state[2] = state[2], state[0]


def compare(cell, result, reference):
    t, v, ledger = reference
    ref = np.stack(
        [np.interp(result.times / result.times[-1] * t[-1], t, rail) for rail in v.T],
        axis=1,
    )
    fast = result.rails
    phasor = fundamental(fast[:, 4:8], cell.orbit)
    golden = fundamental(ref[:, 4:8], cell.orbit)
    if min(np.abs(golden)) < 0.2 * cell.vdd or min(np.abs(phasor)) < 0.2 * cell.vdd:
        raise ValueError("clock amplitude too small")
    phase = np.angle(phasor / golden, deg=True)
    difference = np.abs(fast - ref)
    signal = np.unravel_index(np.argmax(difference[:, 8:]), difference[:, 8:].shape)
    fast_bits, fast_margin = words(cell, fast)
    ref_bits, ref_margin = words(cell, ref)
    target = np.array(list(expected(cell)))
    return {
        "spice_ref_err_pct": 100 * (result.ledger["battery"] / ledger["battery"] - 1),
        "core_err_pct": 100 * (result.ledger["core"] / ledger["core"] - 1),
        "phase_err_deg": np.max(abs(phase)),
        "phase_err_basis": "maximum clock fundamental phase difference vs ngspice after p0 alignment",
        "period_err_pct": 100 * (result.times[-1] / t[-1] - 1),
        "clock_max_mv": 1000 * np.max(difference[:, :8]),
        "rail_max_mv": 1000 * np.max(difference[:, 8:]),
        "worst_signal": cell.signals[signal[1]],
        "spice_closure_mv": 1000 * np.max(abs(v[-1] - v[0])),
        "fast_bit_errors": int(np.count_nonzero(fast_bits != target)),
        "spice_bit_errors": int(np.count_nonzero(ref_bits != target)),
        "fast_peak_error_mv": fast_margin,
        "spice_peak_error_mv": ref_margin,
        "spice_ledger_j": ledger,
        "spice_residual_pct": network_balance(ledger),
        **balance(result.ledger, ledger),
    }


def phase_load_f(cell, copies, result):
    s = result.rails[:, 4:8]
    i = (result.rails[:, :4] - s) / cell.resistance / copies
    freq = cell.orbit / result.times[-1]
    admittance = fundamental(i, cell.orbit) / fundamental(s, cell.orbit)
    return admittance.imag / (2 * pi * freq)


def asta(cell, metrics):
    if len(cell.seeds) != 1 or cell.memory:
        raise ValueError("only a single Fredkin tile maps to an Engine 3 standard cell")
    freq = 1 / metrics["period_s"]
    ramp = 0.5 / freq
    loads = np.array(metrics["phase_load_f_per_tile"])
    capacitance = np.sqrt(np.mean(loads**2))
    count = metrics["copies"] * len(loads)
    ledger = metrics["ledger_j"]
    adiabatic = ledger["adiabatic"] / count
    if adiabatic <= 0 or min(loads) <= 0:
        raise ValueError("invalid effective resistance or capacitance")
    resistance = adiabatic * ramp / (2 * (capacitance * cell.vdd) ** 2)
    entry = {
        "name": "q2_fredkin",
        "r_on_ohm": resistance,
        "sine_r_on_ohm": resistance * 8 / pi**2,
        "c_eff_f": capacitance,
        "e_adiab_j": adiabatic,
        "e_leak_j": ledger["leakage"] / count,
        "e_nonadiab_j": ledger["nonadiabatic"] / count,
        "phase_err_deg": metrics["phase_err_deg"],
        "spice_ref_err_pct": max(
            abs(metrics["spice_ref_err_pct"]), abs(metrics["core_err_pct"])
        ),
        "ledger_residual_pct": metrics["ledger_residual_pct"],
    }
    return {
        "schema_version": "recant.asta_char.v1",
        "pdk": cell.process,
        "corner": "TT",
        "temp_c": 27,
        "vdd_v": cell.vdd,
        "f_clk_hz": freq,
        "t_ramp_s": ramp,
        "waveform": "sine",
        "phase_err_basis": metrics["phase_err_basis"],
        "scope": "mean per phase stage per cycle, four stages per Fredkin tile",
        "rc_basis": "RMS phase capacitance, Engine 3 E = 2 R (C V)^2 / t_ramp, sine E = pi^2 R_sine (C V)^2 / (4 t_ramp)",
        "cells": [entry],
    }


def encode(record):
    return json.dumps(record, sort_keys=True, indent=2, allow_nan=False)
