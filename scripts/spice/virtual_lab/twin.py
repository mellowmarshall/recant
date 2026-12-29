import hashlib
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
    endurance_required: bool = False
    min_cycles: int = 3
    stimulus: str = "active"
    quad_limit_deg: float = 15.0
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
    dir_req_gate_p0_low: bool = False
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


@dataclass(frozen=True)
class Deck:
    net: Netlist
    coil: object
    header: list
    control: list
    common: str
    solvers: tuple
    inputs: tuple

    def key(self):
        parts = [*self.header, *self.net.lines, *self.net.saves(), *self.control]
        text = "\n".join([*parts, self.common, *self.solvers, *self.inputs])
        return hashlib.sha256(text.encode()).hexdigest()


def file_sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def build(case, paths, core):
    net = Netlist()
    coil = emit_board(net, case)
    emit_package(net, case)
    emit_control(net, case, paths.artifacts)
    leaves = [f"lf{k}" for k in range(4)]
    emit_htree(net, paths.artifacts, [f"rt{k}" for k in range(4)], leaves)
    emit_core(net, core, case.rows, leaves, case.stimulus)
    net.save(*leaves, "pgnd", "star", "vdd", "osc", "launch", "vioa", "d_star")
    net.save(*(f"d_{name}" for name in CLOCK_PADS), *(f"rt{k}" for k in range(4)))
    check(net.lines, net.blocks)
    return net, coil


def prepare(case, paths, core):
    net, coil = build(case, paths, core)
    period = 1.0 / case.freq_hz
    stop, step = case.cycles * period + case.enable_s, period / case.steps
    return Deck(
        net=net,
        coil=coil,
        header=model_header(paths, case.corner, case.temp),
        control=[f"tran {step:.12e} {stop:.12e} 0 {step:.12e}"],
        common=f"maxord=2 gmin=1e-14 reltol=8e-5 abstol={case.abstol} chgtol=5e-14 trtol=20 itl4=60 {case.options}",
        solvers=(f"method={case.method}", *RETRIES),
        inputs=(file_sha256(case.coil_json),) if case.coil_json else (),
    )


def simulate(case, paths, deck, timeout=480):
    for attempt, solver in enumerate(deck.solvers):
        try:
            data, meta = run_deck(
                paths,
                case.tag,
                deck.header,
                deck.net.lines,
                deck.net.saves(),
                deck.control,
                timeout,
                f"{deck.common} {solver}",
            )
        except StepError:
            if attempt == len(deck.solvers) - 1:
                raise
            continue
        return Trace(data), {**meta, "attempt": attempt, "solver": solver}
