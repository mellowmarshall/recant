import argparse
from contextlib import nullcontext
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from circuit import Tank, array, extracted_row
from memory import with_read_ports, read_error_mv
from measure import asta, balance, compare, encode, phase_load_f
from reference import reference
from shooting import Simulator
from spice import Spice


def arguments(argv=None):
    parser = argparse.ArgumentParser(
        description="Shoot a periodic R4LAL-2W orbit and optionally compare with live ngspice 45.2.",
        epilog="Requires Python 3.10+, NumPy 2+, g++ with C++17 and a scratch directory "
        "with ngspice and pinned GF180 design.ngspice and "
        "sm141064.ngspice or ASAP7 bsimcmg.osdi and asap7_tt_osdi.lib. "
        "Use one CPU worker. V1 uses a dense Jacobian, Fredkin tiles or the pinned Track 8 row, "
        "lumped clock resistance and no arbitrary signal-wire resistance. "
        "Copies share clock rails and data. Compare repeated tiles with --grouped first. "
        "Macro results are whole-island energies in the benchmark JSON. Only the single "
        "Fredkin tile has an Engine 3 cell mapping.",
    )
    parser.add_argument("workspace", type=Path)
    parser.add_argument("--process", choices=["gf180", "asap7"], default="gf180")
    parser.add_argument("--copies", type=int, default=1)
    parser.add_argument(
        "--cold",
        action="store_true",
        help="time a fresh build and all BSIM sweeps in an empty temporary cache",
    )
    parser.add_argument(
        "--steps", type=int, help="steps per clock, default 192 or 384–576 with SRAM"
    )
    parser.add_argument(
        "--intervals", type=int, default=32, help="LUT intervals before padding"
    )
    parser.add_argument(
        "--seed",
        type=int,
        choices=range(8),
        nargs="+",
        default=[5],
        help="one or more distinct Fredkin words sharing the four clock rails",
    )
    parser.add_argument(
        "--row", type=Path, help="Track 8 extracted GF180 TT Seed A deck"
    )
    parser.add_argument(
        "--sram",
        action="store_true",
        help="four interleaved R-SRAM read ports per tile",
    )
    parser.add_argument(
        "--tank",
        action="store_true",
        help="autonomous four-phase LC with behavioral pilot",
    )
    parser.add_argument(
        "--golden",
        action="store_true",
        help="expand all replicas for live BSIM validation",
    )
    parser.add_argument(
        "--cycles", type=int, help="ngspice transient clocks, including startup"
    )
    parser.add_argument(
        "--asta",
        type=Path,
        help="write a validated q2_fredkin A-STA entry per phase stage",
    )
    parser.add_argument(
        "--grouped",
        action="store_true",
        help="use GF180 m= and scaled capacitors in ngspice",
    )
    args = parser.parse_args(argv)
    if args.grouped and (args.process != "gf180" or not args.golden):
        parser.error("--grouped requires --golden and GF180")
    if args.row and (args.process != "gf180" or args.seed != [5]):
        parser.error("extracted row uses GF180 TT and fixed Seed A")
    if args.tank and args.process != "gf180":
        parser.error("tank sizing requires GF180")
    if args.asta and not args.golden:
        parser.error("A-STA export requires --golden")
    if args.asta and (args.row or args.sram or len(args.seed) != 1):
        parser.error(
            "macro results have no Engine 3 cell mapping. Use --golden without --asta"
        )
    if args.steps is None:
        args.steps = 192
        if args.sram:
            args.steps = 576 if args.row or args.copies > 25 else 384
    if args.steps % 4:
        parser.error("steps must be a multiple of four")
    return args


def benchmark(args):
    start = time.perf_counter()
    spice = Spice(args.workspace, args.process)
    cell = (
        extracted_row(args.row) if args.row else array(args.process, tuple(args.seed))
    )
    if args.sram:
        cell = with_read_ports(cell)
    trim = cell.trim_clocks() if args.row and args.tank else [0.0] * 4
    tank = Tank.design(cell, args.copies) if args.tank else None
    cycles = (
        args.cycles
        if args.cycles is not None
        else (max(24, 3 * cell.orbit) if tank else max(6, 2 * cell.orbit))
    )
    if not cell.orbit * 2 <= cycles <= 96 or cycles % cell.orbit:
        raise ValueError(
            "reference length must cover 2 or more complete orbits, up to 96 clocks"
        )
    devices = len(cell.fets) * args.copies
    if devices > 110000 or (args.golden and not args.grouped and devices > 52000):
        raise ValueError("device budget exceeded")
    cache = TemporaryDirectory(dir=spice.root) if args.cold else nullcontext(spice.root)
    with cache as path:
        spice.cache = Path(path)
        engine = Simulator(spice, cell, args.copies, tank, args.steps, args.intervals)
        ready = time.perf_counter()
        result = engine.solve()
        elapsed = time.perf_counter() - ready
    full = ready - start + elapsed
    report = {
        "process": cell.process,
        "orbit_clocks": cell.orbit,
        "period_s": result.times[-1] / cell.orbit,
        "physical_mos": devices,
        "representative_mos": len(cell.fets),
        "copies": args.copies,
        "scope": "whole island per clock, identical copies share one solved tile",
        "asta_cell": "q2_fredkin" if len(cell.seeds) == 1 and not cell.memory else None,
        "circuit": "Track 8 extracted MAC row" if args.row else "R4LAL-2W Fredkin",
        "sram_read_ports_per_tile": 4 if args.sram else 0,
        "seeds": cell.seeds,
        "steps": args.steps,
        "tank": bool(tank),
        "setup_s": ready - start,
        "solve_s": elapsed,
        "with_setup_s": full,
        "cache": "empty" if args.cold else "reuse if available",
        "shots": result.shots,
        "newton_iterations": result.iterations,
        "closure_mv": 1000 * result.closure,
        "phase_load_f_per_tile": phase_load_f(cell, args.copies, result).tolist(),
        "ledger_j": result.ledger,
        **balance(result.ledger),
    }
    if tank:
        report.update(
            trim_f_per_tile=trim, tank_pad_f=tank.capacitance, tank_l_h=tank.inductance
        )
    if args.sram:
        report["read_error_mv"] = read_error_mv(cell, result.rails)
    if args.golden:
        ref_start = time.perf_counter()
        golden = reference(
            spice, cell, args.copies, tank, args.steps, cycles, args.grouped
        )
        ref_time = time.perf_counter() - ref_start
        report.update(compare(cell, result, golden))
        report.update(
            baseline="ngspice 45.2 grouped"
            if args.grouped
            else "ngspice 45.2 explicit",
            reference_total_s=ref_time,
            spice_instances=len(cell.fets) if args.grouped else devices,
            spice_s=spice.elapsed,
            spice_cycles=cycles,
            warm_speedup=spice.elapsed / elapsed,
            with_setup_speedup=spice.elapsed / full,
        )
        if args.sram:
            report["spice_read_error_mv"] = read_error_mv(cell, golden[1][1:])
        if args.asta:
            if (
                report["fast_bit_errors"]
                or report["spice_bit_errors"]
                or report["spice_closure_mv"] > 0.01 * cell.vdd * 1000
            ):
                raise ValueError("logic mismatch, refusing A-STA characterization")
            if (
                abs(report["core_err_pct"]) > 5.0
                or abs(report["spice_ref_err_pct"]) > 5.0
                or report["ledger_residual_pct"] > 1.0
            ):
                raise ValueError("energy mismatch, refusing A-STA characterization")
            args.asta.write_text(encode(asta(cell, report)) + "\n")
    return report


if __name__ == "__main__":
    print(encode(benchmark(arguments())))
