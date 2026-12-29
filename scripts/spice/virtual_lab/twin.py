from dataclasses import asdict, dataclass
from pathlib import Path

from .board import emit_board
from .control import emit_control
from .engine import CORNERS, Netlist, StepError, Trace, model_header, run_deck
from .isolation import check
from .package import CLOCK_PADS, emit_package
from .silicon import emit_core, emit_htree

RETRIES = ("method=gear", "method=trap abstol=1e-7 reltol=2e-4")


@dataclass(frozen=True)
class Case:
    tag: str
    corner: str = "TT"
    vdd: float = 1.80
    vio: float = 3.3
    vio_ohm: float = 0.1
    rows: int = 32
    freq_hz: float = 1.0e6
    cycles: float = 22
    steps: int = 200
    method: str = "trap"
    options: str = ""
    temp: float | None = None
    tank: str = "four"
    coil: str = "rm8"
    coil_h: float = 200e-6
    coil_loss: float = 1.0
    coil_json: Path | None = None
    coil_id: str | None = None
    coupling: float = 0.95
    interwinding_pf: float = 6.0
    jumper: bool = True
    board_pdn: bool = True
    board_trim_pf: tuple = (0.0, 0.0, 0.0, 0.0)
    trace_mm: float = 10.0
    star_ohm: float = 1.0e6
    star_drive_ohm: float = 0.0
    star_offset_v: float = 0.0
    star_release_s: float = 0.0
    star_settled_v: float | None = None
    ramp_s: float = 5.0e-6
    bulk_esr_ohm: float = 0.5
    bulk_f: float = 47e-9
    supply_ohm: float = 0.15
    supply_h: float = 20e-9
    abstol: float = 1e-8
    launch: str = "oneshot"
    park: bool = False
    enable_s: float = 6.0e-6
    pump: int = 8
    release: int = 1
    trim_code: tuple = (15, 15, 15, 15)
    core_match_pf: tuple = (0.0, 0.0, 0.0, 0.0)
    crossbar: bool = False
    reverse_s: float = 1.0
    observer: bool = False
    aggressor: bool = False
    aggressor_s: float = 8e-6
    probes: tuple = ()
    drive: bool = False
    drive_gain: float = 1.0
    drive_ohm: float = 50.0
    shunt_ohm: float = 10.0
    wire_mm: float = 2.0
    wire_pitch_mm: float = 0.4
    wire_ohm: float = 0.080
    epad: bool = False
    esd_um2: float = 1500.0
    esd_ohm: float = 5.0
    sentinel: bool = True
    well_ohm: float = 500.0
    decap_core_pf: float = 100.0
    decap_pilot_pf: float = 50.0

    @property
    def temp_c(self):
        return CORNERS[self.corner][1] if self.temp is None else self.temp

    def record(self):
        out = asdict(self)
        out["coil_json"] = str(self.coil_json) if self.coil_json else None
        return out


def build(case, paths, core):
    net = Netlist()
    coil = emit_board(net, case)
    emit_package(net, case)
    emit_control(net, case, paths.artifacts)
    leaves = [f"lf{k}" for k in range(4)]
    emit_htree(net, paths.artifacts, [f"rt{k}" for k in range(4)], leaves)
    emit_core(net, core, case.rows, leaves)
    net.save(*leaves, "pgnd", "star", "vdd", "osc", "launch", "vioa", "d_star")
    net.save(*(f"d_{name}" for name in CLOCK_PADS), *(f"rt{k}" for k in range(4)))
    check(net.lines, net.blocks)
    return net, coil


def simulate(case, paths, core, timeout=480):
    net, coil = build(case, paths, core)
    period = 1.0 / case.freq_hz
    stop = case.cycles * period + case.enable_s
    step = period / case.steps
    control = [f"tran {step:.12e} {stop:.12e} 0 {step:.12e}"]
    header, common = (
        model_header(paths, case.corner, case.temp),
        f"maxord=2 gmin=1e-14 reltol=8e-5 abstol={case.abstol} chgtol=5e-14 trtol=20 itl4=60 {case.options}",
    )
    for attempt, solver in enumerate((f"method={case.method}", *RETRIES)):
        try:
            data, meta = run_deck(
                paths,
                case.tag,
                header,
                net.lines,
                net.saves(),
                control,
                timeout,
                f"{common} {solver}",
            )
        except StepError:
            if attempt == len(RETRIES):
                raise
            continue
        meta.update(attempt=attempt, solver=solver)
        break
    return net, Trace(data), meta, coil


def operating_point(case, paths, core, timeout=600):
    net, coil = build(case, paths, core)
    options = "gmin=1e-13 reltol=1e-4 abstol=1e-10"
    data, meta = run_deck(
        paths,
        case.tag,
        model_header(paths, case.corner, case.temp),
        net.lines,
        net.saves(),
        ["op"],
        timeout,
        options,
    )
    return net, data, meta, coil
