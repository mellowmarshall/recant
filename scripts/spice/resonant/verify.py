import argparse
import json
import math
from numbers import Real
from pathlib import Path
import tempfile

from run import arguments, benchmark


def validate(report):
    checks = {
        "fast_bit_errors": 0,
        "spice_bit_errors": 0,
        "closure_mv": 0.01,
        "spice_closure_mv": 10.0,
        "phase_err_deg": 0.5,
        "period_err_pct": 0.2,
        "rail_max_mv": 25.0,
        "spice_ref_err_pct": 5.0,
        "core_err_pct": 5.0,
        "core_tellegen_pct": 0.1,
        "network_residual_pct": 1.0,
        "channel_err_pct": 1.0,
        "channel_gap_delta_pct": 1.0,
        "ledger_residual_pct": 1.0,
        "spice_residual_pct": 1.0,
    }
    if "read_error_mv" in report:
        checks.update(read_error_mv=228.0, spice_read_error_mv=228.0)
    for field, bound in checks.items():
        if not abs(report[field]) <= bound:
            raise ValueError(f"{field} = {report[field]} exceeds {bound}")
    fast, spice = report["ledger_j"], report["spice_ledger_j"]
    for key in ("battery", "core", "channel"):
        if not 0.95 <= fast[key] / spice[key] <= 1.05:
            raise ValueError(f"{key} energy differs from ngspice by more than 5%")
    work = fast["channel"] + fast["mos_charge_work"] + fast["capacitor_work"]
    match(
        "core_tellegen_pct",
        report["core_tellegen_pct"],
        100 * (fast["core"] - work) / fast["core"],
    )
    for prefix, ledger in (("", fast), ("spice_", spice)):
        gap = 100 * (ledger["core"] - ledger["channel"]) / ledger["core"]
        match(
            prefix + "channel_to_port_gap_pct",
            report[prefix + "channel_to_port_gap_pct"],
            gap,
        )
        match(
            prefix + "channel",
            ledger["channel"],
            sum(ledger[k] for k in ("adiabatic", "leakage", "nonadiabatic")),
        )
    residual = max(
        abs(report[k])
        for k in (
            "core_tellegen_pct",
            "network_residual_pct",
            "channel_err_pct",
            "channel_gap_delta_pct",
        )
    )
    match("ledger_residual_pct", report["ledger_residual_pct"], residual)


def match(field, actual, expected, tolerance=1e-10):
    if (
        isinstance(actual, bool)
        or not isinstance(actual, Real)
        or not math.isfinite(actual)
        or not abs(actual - expected) <= tolerance * abs(expected)
    ):
        raise ValueError(f"invalid {field}: got {actual!r}, expected {expected!r}")


def validate_export(char, report):
    for key, expected in {
        "schema_version": "recant.asta_char.v1",
        "pdk": report["process"],
        "corner": "TT",
        "waveform": "sine",
        "phase_err_basis": report["phase_err_basis"],
    }.items():
        if char[key] != expected:
            raise ValueError(f"unexpected A-STA {key}")
    vdd = {"gf180": 1.9, "asap7": 0.7}[report["process"]]
    ramp = report["period_s"] / 2
    match("temp_c", char["temp_c"], 27)
    match("vdd_v", char["vdd_v"], vdd)
    match("f_clk_hz", char["f_clk_hz"], 1 / report["period_s"])
    match("t_ramp_s", char["t_ramp_s"], ramp)
    if not isinstance(char["cells"], list) or len(char["cells"]) != 1:
        raise ValueError("expected one standard cell")
    entry = char["cells"][0]
    if entry["name"] != "q2_fredkin" or entry["name"] != report["asta_cell"]:
        raise ValueError("unknown Fredkin cell name")
    error = max(abs(report["spice_ref_err_pct"]), abs(report["core_err_pct"]))
    for key, target in (
        ("phase_err_deg", report["phase_err_deg"]),
        ("spice_ref_err_pct", error),
        ("ledger_residual_pct", report["ledger_residual_pct"]),
    ):
        match(key, entry[key], target)
    stage_count = 4 * report["copies"]
    for key, loss in (
        ("e_adiab_j", "adiabatic"),
        ("e_leak_j", "leakage"),
        ("e_nonadiab_j", "nonadiabatic"),
    ):
        if entry[key] <= 0:
            raise ValueError(f"nonpositive {key}")
        total = entry[key] * stage_count
        match(key, total, report["ledger_j"][loss])
        match(key + " vs ngspice", total, report["spice_ledger_j"][loss], 0.05)
    c = math.sqrt(sum(x * x for x in report["phase_load_f_per_tile"]) / 4)
    match("c_eff_f", entry["c_eff_f"], c)
    match("r_on_ohm", entry["r_on_ohm"] * 2 * (c * vdd) ** 2 / ramp, entry["e_adiab_j"])
    match(
        "sine_r_on_ohm",
        entry["sine_r_on_ohm"] * (math.pi * c * vdd) ** 2 / (4 * ramp),
        entry["e_adiab_j"],
    )


def main():
    parser = argparse.ArgumentParser(
        description="Live BSIM4 and optional BSIM-CMG regression runs"
    )
    parser.add_argument("workspace", type=Path)
    parser.add_argument("--row", type=Path)
    parser.add_argument("--asap7", action="store_true")
    parser.add_argument(
        "--cold",
        action="store_true",
        help="rebuild the kernel and BSIM tables for each case",
    )
    parser.add_argument(
        "--expanded", action="store_true", help="include 10000 explicit BSIM instances"
    )
    parser.add_argument(
        "--expanded-50k",
        action="store_true",
        help="include 50000 explicit BSIM instances",
    )
    args = parser.parse_args()
    cases = [
        [],
        ["--seed", "0", "5", "7", "--copies", "2"],
        ["--tank"],
        ["--tank", "--sram", "--copies", "25", "--grouped"],
        ["--tank", "--sram", "--copies", "125", "--grouped", "--cycles", "18"],
    ]
    if args.expanded:
        cases.append(["--tank", "--sram", "--copies", "25"])
    if args.expanded_50k:
        cases.append(["--tank", "--sram", "--copies", "125", "--cycles", "18"])
    if args.row:
        cases.append(["--row", str(args.row)])
        cases.append(["--row", str(args.row), "--tank", "--sram"])
    if args.asap7:
        cases.append(["--process", "asap7"])
    with tempfile.TemporaryDirectory(dir=args.workspace) as temp:
        for i, case in enumerate(cases):
            path = Path(temp) / f"{i}.json"
            command = [str(args.workspace), "--golden", *case]
            if args.cold:
                command.append("--cold")
            if not any(k in case for k in ("--sram", "--row", "--seed")):
                command.extend(["--asta", str(path)])
            opts = arguments(command)
            report = benchmark(opts)
            print(json.dumps(report, allow_nan=False), flush=True)
            validate(report)
            if opts.asta:
                validate_export(json.loads(path.read_text()), report)
            elif report["asta_cell"] is not None:
                raise ValueError("macro accidentally mapped to a standard cell")


if __name__ == "__main__":
    main()
