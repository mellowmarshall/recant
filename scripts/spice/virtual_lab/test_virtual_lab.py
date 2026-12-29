import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from math import pi, sqrt
from pathlib import Path

HERE = Path(__file__).resolve()
sys.path.insert(0, str(HERE.parents[1]))

from virtual_lab import coils  # noqa: E402

try:
    import numpy as np
except ModuleNotFoundError:
    np = None

TOOLS = Path((HERE.parents[3] / "config" / "tools-dir").read_text().strip())
DATA = TOOLS.parent / "recant"
ENGINE2 = DATA / "sim-engine2-3dem" / "em3d_resonator_v1.json"
NGSPICE = TOOLS / "bin" / "ngspice"
PDK = TOOLS / "pdk" / "gf180mcuD" / "models" / "ngspice"
OMEGA = 2 * pi * 1e6


def port_q(l_h, rac, cp, rcore):
    z = 1 / (1 / complex(rac, OMEGA * l_h) + 1 / rcore + 1j * OMEGA * cp)
    return z.imag / z.real


def entry(**changes):
    l_h, rac, cp = 193.0e-6, 3.468, 3.848e-12
    record = {
        "domain": "wound_coil_1mhz",
        "id": "coil_a",
        "f_hz": 1.0e6,
        "l_h": l_h,
        "r_ac_ohm": rac,
        "r_dc_ohm": 0.676,
        "c_p_f": cp,
        "q_eff": port_q(l_h, rac, cp, 1e18),
        "q_eff_basis": "port_with_cp",
        "q_winding": OMEGA * l_h / rac,
        "q_thermal_derated": 338.0,
        "f_srf_hz": 1 / (2 * pi * sqrt(l_h * cp)),
        "solver_err_pct": 1.157,
        "verified_by_exact_pde": True,
    }
    record.update(changes)
    return {k: v for k, v in record.items() if v is not None}


def single(**changes):
    return {"schema_version": coils.EM3D_SCHEMA, **entry(**changes)}


def bundle(*entries, key="entries"):
    return {"schema_version": coils.EM3D_SCHEMA, key: list(entries)}


class Folder:
    def setUp(self):
        holder = tempfile.TemporaryDirectory()
        self.addCleanup(holder.cleanup)
        self.folder = Path(holder.name)

    def read(self, document, coil_id=None, temp_c=27.0):
        path = self.folder / "coil.json"
        path.write_text(json.dumps(document))
        return coils.from_em3d(path, temp_c, coil_id)

    def refuse(self, document, text, coil_id=None):
        with self.assertRaisesRegex(coils.CoilRecordError, text):
            self.read(document, coil_id)


class InterfaceBTests(Folder, unittest.TestCase):
    def test_port_basis_adds_no_core_loss(self):
        coil = self.read(single())
        self.assertEqual(coil.rcore_ohm, coils.LOSSLESS_OHM)
        self.assertAlmostEqual(coil.port_q / entry()["q_eff"], 1, places=5)

    def test_core_loss_is_solved_from_port_admittance(self):
        e = entry()
        q_eff = port_q(e["l_h"], e["r_ac_ohm"], e["c_p_f"], 4.0e5)
        coil = self.read(single(q_eff=q_eff))
        self.assertAlmostEqual(coil.rcore_ohm / 4.0e5, 1, places=6)
        self.assertAlmostEqual(coil.port_q / q_eff, 1, places=9)

    def test_winding_basis_excludes_cp(self):
        e = entry()
        q_eff = port_q(e["l_h"], e["r_ac_ohm"], 0.0, 4.0e5)
        coil = self.read(single(q_eff=q_eff, q_eff_basis="winding_before_cp"))
        self.assertAlmostEqual(coil.rcore_ohm / 4.0e5, 1, places=6)
        self.assertLess(coil.port_q, q_eff)

    def test_domain_is_enforced_on_both_shapes(self):
        for domain in (None, "htree", "interposer_spiral"):
            self.refuse(single(domain=domain), "0 in the domain")
            self.refuse(bundle(entry(domain=domain)), "0 in the domain")
            self.refuse(bundle(entry(domain=domain)), "0 in the domain", "coil_a")

    def test_bad_values_are_refused(self):
        cases = {
            "f_hz": (None, 2.0e6, 0.99e6),
            "l_h": (-1.0, float("nan"), "1", True),
            "solver_err_pct": (None, 5.01, -1.0),
            "q_thermal_derated": (None, 0.0, float("inf")),
            "q_winding": (200.0,),
            "q_eff_basis": (None, "port_with_cp_at_25c"),
            "q_eff": (900.0,),
            "r_dc_ohm": (4.0,),
            "f_srf_hz": (9.0e6,),
        }
        for key, values in cases.items():
            for value in values:
                with self.subTest(key=key, value=value):
                    self.refuse(single(**{key: value}), key)

    def test_selection(self):
        a, b = entry(), entry(id="coil_b")
        other = entry(id="tree", domain="htree")
        self.assertEqual(self.read(bundle(a, other)).kind, "em3d")
        self.assertEqual(self.read(bundle(a, b), "coil_b").kind, "em3d")
        self.assertEqual(self.read(bundle(a, key="resonators")).kind, "em3d")
        legacy = entry(id=None, coil_id="old")
        self.assertEqual(self.read(bundle(legacy, b), "old").kind, "em3d")
        self.refuse(bundle(a, b), "2 verified")
        self.refuse(bundle(a, a), "2 verified", "coil_a")
        self.refuse(bundle(a, b), "0 candidates", "missing")
        self.refuse(single(), "0 candidates", "missing")
        self.refuse(single(verified_by_exact_pde="true"), "0 verified")
        self.refuse({**bundle(a), "resonators": [b]}, "only one")
        self.refuse(entry(), "schema_version")
        self.refuse(single(coil_id="other"), "disagree")

    @unittest.skipUnless(ENGINE2.exists(), "no Engine 2 export on this host")
    def test_engine2_export(self):
        names = coils.verified_ids(ENGINE2)
        self.assertIn("coil_1mhz_opt_3_gf180_250uh", names)
        document = coils.read_document(ENGINE2)
        for name in names:
            with self.subTest(name=name):
                q_eff = coils.select_record(document, name)["q_eff"]
                coil = coils.from_em3d(ENGINE2, 27.0, name)
                self.assertEqual(coil.rcore_ohm, coils.LOSSLESS_OHM)
                self.assertAlmostEqual(coil.port_q / q_eff, 1, places=5)
        with self.assertRaises(coils.CoilRecordError):
            coils.from_em3d(ENGINE2, 27.0)
        for name in ("glass_rf_opt_1_250mhz", "thermal_stack_8tier_opt_1"):
            with self.assertRaises(coils.CoilRecordError):
                coils.from_em3d(ENGINE2, 27.0, name)


@unittest.skipIf(np is None, "numpy is not installed")
class CacheTests(Folder, unittest.TestCase):
    def setUp(self):
        super().setUp()
        from virtual_lab import engine, schedule, twin

        self.schedule, self.twin = schedule, twin
        self.paths = engine.Paths(self.folder, self.folder, self.folder, self.folder)
        self.record = self.folder / "coil.json"
        self.calls = []

    def key(self, case):
        from virtual_lab import board, engine

        net = engine.Netlist()
        coil = board.emit_tank(net, case)
        inputs = (self.twin.file_sha256(case.coil_json),)
        return self.twin.Deck(net, coil, [], [], "", (), inputs).key()

    def run_case(self, **changes):
        case = self.twin.Case("cached", coil_json=self.record, **changes)

        def worker(case):
            self.calls.append(case.tag)
            return {"tag": case.tag, "case": case.record(), "passed": True}

        with redirect_stdout(StringIO()):
            done = self.schedule.run_all(self.paths, [case], self.key, worker, 1, 0.0)
        return done["cached"]

    def test_edit_at_the_same_path_runs_again(self):
        self.record.write_text(json.dumps(single()))
        first = self.run_case()
        self.run_case()
        self.assertEqual(len(self.calls), 1)
        for changes in ({"q_eff": 300.0}, {"q_eff": 300.0, "q_thermal_derated": 1.0}):
            self.record.write_text(json.dumps(single(**changes)))
            again = self.run_case()
            self.assertNotEqual(again["input_sha256"], first["input_sha256"])
            first = again
        self.assertEqual(len(self.calls), 3)

    def test_changed_analysis_runs_again(self):
        self.record.write_text(json.dumps(single()))
        self.run_case()
        stored = self.folder / "cached.json"
        data = json.loads(stored.read_text())
        stored.write_text(json.dumps({**data, "analysis_sha256": "old"}))
        self.run_case()
        self.assertEqual(len(self.calls), 2)

    def test_changed_stability_limits_recheck_the_same_deck(self):
        self.record.write_text(json.dumps(single()))
        self.run_case()
        self.run_case(endurance_required=True)
        self.run_case(endurance_required=True, quad_limit_deg=5.0)
        self.assertEqual(len(self.calls), 3)


@unittest.skipIf(np is None, "numpy is not installed")
class CalibrationGateTests(Folder, unittest.TestCase):
    def tuned(self, residual_pct=0.003, **changes):
        from virtual_lab.campaign import tuned
        from virtual_lab.energy import closes, judge
        from virtual_lab.engine import Paths
        from virtual_lab.schedule import store

        paths = Paths(self.folder, self.folder, self.folder, self.folder)
        ports = [{"C_pF": c} for c in (116.0, 104.0, 105.0, 94.0)]
        book = {"residual_pct": residual_pct, "residual_bat_pct": residual_pct}
        result = {"tag": "cal_std_TT", "ports": ports, "energy": book}
        judge(result, logic=True, energy=closes(book))
        judge(result, calibration=all(p["C_pF"] > 0 for p in ports))
        store(paths, {**result, **changes})
        return tuned(paths, "TT", "std")

    def test_only_a_complete_pass_is_accepted(self):
        self.assertEqual(self.tuned(), ((0.0, 12.0, 11.0, 22.0), 116.0))
        with self.assertRaisesRegex(SystemExit, "'passed', 'energy'"):
            self.tuned(residual_pct=0.3018)
        calibrated = {"calibration": True}
        for changes in (
            {"passed": False},
            {"passed": None},
            {"verdicts": calibrated},
            {"verdicts": {}},
        ):
            with self.subTest(changes=changes), self.assertRaises(SystemExit):
                self.tuned(**changes)


@unittest.skipIf(np is None, "numpy is not installed")
class LedgerGateTests(Folder, unittest.TestCase):
    def book(self, trace, net, a, b):
        from virtual_lab.energy import residual_pct
        from virtual_lab.engine import ledger

        book = ledger(net, trace, a, b)
        battery = book["source_J"]["battery"]
        book["residual_bat_pct"] = residual_pct(book, battery)
        return book

    def test_io_supply_cannot_hide_a_battery_error(self):
        from virtual_lab.energy import closes, residual_pct

        book = {"supplied_J": 74.0, "used_J": 74.0 - 0.01, "residual_pct": 0.0135}
        book["residual_bat_pct"] = residual_pct(book, 1.0)
        self.assertAlmostEqual(book["residual_bat_pct"], 1.0, places=6)
        self.assertFalse(closes(book))

    def test_one_failed_check_fails_the_run(self):
        from virtual_lab.energy import judge

        out = judge({}, logic=True, energy=False)
        self.assertFalse(out["passed"])
        self.assertTrue(judge({}, logic=True, energy=True)["passed"])

    @unittest.skipUnless(NGSPICE.exists() and PDK.exists(), "no pinned ngspice")
    def test_unmetered_load_fails_in_live_ngspice(self):
        from virtual_lab import coils as tank
        from virtual_lab.energy import closes
        from virtual_lab.engine import Netlist, Paths, Trace, run_deck

        paths = Paths(self.folder, NGSPICE, PDK, self.folder)
        for tag, extra, expected in (
            ("metered", [], True),
            ("unmetered", ["Rhidden p 0 1e6"], False),
        ):
            net = Netlist()
            net.source("bat", "s", "0", "SIN(0 0.9 1e6)", "battery")
            net.r("src", "s", "p", 1e4, "source")
            tank.emit_single(net, 0, "p", "0", tank.rm8(27, 50.0))
            net.c("load", "p", "0", 120e-12, "load")
            net.raw(*extra)
            options = "method=trap reltol=1e-5 abstol=1e-12"
            control = ["tran 5n 30u 0 5n"]
            data, _ = run_deck(
                paths, tag, [], net.lines, net.saves(), control, 30, options
            )
            book = self.book(Trace(data), net, 10e-6, 30e-6)
            with self.subTest(tag=tag, residual=book["residual_pct"]):
                self.assertEqual(closes(book), expected)

    def test_aggressor_gate_energy_has_a_port(self):
        from virtual_lab.control import emit_aggressor
        from virtual_lab.engine import Netlist
        from virtual_lab.isolation import elements, nodes
        from virtual_lab.twin import Case

        net = Netlist()
        emit_aggressor(net, Case("x", aggressor=True))
        self.assertIn(("aggi", "agg", "aggressor_gate"), net.ports)
        devices = [n for n in elements(net.lines) if n[0] in "MX"]
        self.assertTrue(devices)
        self.assertFalse(any("agg" in nodes(line) for line in devices))

    def test_rail_clamps_sit_beside_the_domain_meters(self):
        from virtual_lab.engine import Netlist
        from virtual_lab.package import emit_package
        from virtual_lab.twin import Case

        net = Netlist()
        emit_package(net, Case("x"))
        ports = {name: node for name, node, _ in net.ports}
        self.assertEqual(ports["ioa"], "d_vio")
        self.assertEqual(ports["cl_io"], "d_vio")
        self.assertEqual(ports["cl_core"], "d_vcore")
        self.assertEqual(ports["cl_pil"], "d_vpil")


@unittest.skipIf(np is None, "numpy is not installed")
class ReturnCheckTests(unittest.TestCase):
    PERIOD, VDD, TURN = 1e-6, 1.8, 5

    def trace(self, steps):
        from virtual_lab.engine import Trace
        from virtual_lab.silicon import run_dot

        peaks = (np.arange(len(steps)) + 0.25) * self.PERIOD
        waves = {"time": peaks}
        for bit in range(18):
            ones = []
            for step in steps:
                x, a = run_dot(step)[bit // 6]
                ones.append((x << 4 | a) >> (5 - bit % 6) & 1)
            high = np.array(ones) * self.VDD
            waves[f"x0b{bit:02d}c0z1h"] = high
            waves[f"x0b{bit:02d}c0z0h"] = self.VDD - high
        return Trace(waves), peaks

    def check(self, steps, spoil=None):
        from virtual_lab.reversal import measure_return

        trace, peaks = self.trace(steps)
        if spoil:
            spoil(trace)
        when = peaks[min(self.TURN, len(peaks) - 1)]
        return measure_return(trace, peaks, when, self.VDD, self.PERIOD)

    def test_measured_return_passes(self):
        out = self.check([0, 1, 2, 3, 4, 5, 4, 3, 2, 1, 0])
        self.assertTrue(out["returned_home"])
        self.assertEqual((out["forward_steps"], out["reverse_steps"]), (5, 5))
        self.assertEqual(out["home_words"], out["return_words"])

    def test_truncated_trace_fails(self):
        for steps in ([0, 1, 2, 3, 4, 5], [0, 1, 2, 3, 4, 5, 4, 3, 2, 1]):
            out = self.check(steps)
            self.assertFalse(out["returned_home"])
            self.assertIsNone(out["return_words"])

    def test_trace_that_never_reverses_fails(self):
        out = self.check(list(range(11)))
        self.assertFalse(out["returned_home"])
        self.assertNotEqual(out["home_words"], out["return_words"])

    def test_invalid_rail_at_the_return_fails(self):
        def spoil(trace):
            trace.data["x0b03c0z1h"][-1] = 0.5 * self.VDD

        out = self.check([0, 1, 2, 3, 4, 5, 4, 3, 2, 1, 0], spoil)
        self.assertFalse(out["returned_home"])


@unittest.skipIf(np is None, "numpy is not installed")
class EnduranceTests(unittest.TestCase):
    def measure(
        self,
        cycles=112,
        drain=0.002,
        droop=0.003,
        phase=3,
        stop=None,
        spoil=None,
        required=True,
        **changes,
    ):
        from virtual_lab.engine import Netlist, Trace
        from virtual_lab.measure import summarize
        from virtual_lab.twin import Case

        case = Case(
            "check",
            cycles=cycles,
            stimulus="all_zero",
            sentinel=False,
            endurance_required=required,
            **changes,
        )
        net = Netlist()
        net.source("bat", "bat", "0", "1", "battery")
        net.r("load", "bat", "0", 1, "coil_copper")
        net.inductor("tank", "p", "0", 1, "coil_field")
        t = np.linspace(0, case.enable_s + cycles * 1e-6, (cycles + 6) * 100 + 1)
        u = (t - case.enable_s) * 1e6
        zero = np.zeros_like(t)
        high = zero + case.vdd
        load = np.where(u < 0.25, case.vdd, 0)
        data = {
            "time": t,
            "bat": zero + 1,
            "i(vbat)": zero + drain - 1,
            "i(ltank)": np.sqrt(2 * (1e-4 - drain * t)),
            "init": load,
            "ld": load,
            "vdd": high,
            "vioa": high,
            "pgnd": zero,
            "star": high / 2,
            "i(vos)": zero,
            "i(vio)": zero,
            "b_vcore": high,
            "b_vpil": high,
            "i(lw1)": zero,
            "i(lw29)": zero,
        }
        for k in range(4):
            angle = 2 * pi * (u - 0.5 - k / 4 - (phase / 360 if k == 1 else 0))
            wave = np.sin(angle)
            if k == 2:
                wave = np.where((u > 19) & (wave > 0), (1 - droop) * wave, wave)
            if stop is not None:
                wave = np.where(u > stop, -1, wave)
            data[f"d_ck{k}"] = data[f"d_tk{k}"] = (1 + wave) * case.vdd / 2
            data[f"i(vesd_ck{k})"] = data[f"i(vesd_tk{k})"] = zero
            for b in range(5):
                data[f"bt{k}{b}"] = zero
        for bit in range(18):
            data[f"x0b{bit:02d}c0z0h"] = high
            data[f"x0b{bit:02d}c0z1h"] = zero
        if spoil:
            spoil(data, u)
        return summarize(net, Trace(data), case, {}, None)

    def reject(self, reason, **changes):
        out = self.measure(**changes)
        self.assertFalse(out["passed"])
        self.assertFalse(out["endurance_verified"])
        self.assertFalse(out["tank_stable"])
        self.assertEqual(out["stability_failures"], [reason])
        return out

    def test_only_long_healthy_trace_verifies_endurance(self):
        out = self.measure()
        self.assertTrue(out["passed"])
        self.assertTrue(out["endurance_verified"])
        self.assertTrue(out["tank_stable"])
        metrics = out["stability"]
        self.assertGreaterEqual(metrics["cycles"], 100)
        self.assertLess(metrics["crest_droop_pct"], 0.5)
        self.assertLess(metrics["tank_drain_pct"], 0.5)
        self.assertLess(metrics["quad_err_deg"], 5)
        self.reject("min_cycles", cycles=24)
        self.reject("min_cycles", min_cycles=120)

    def test_early_pass_then_crest_droop_or_oscillator_stop(self):
        short = self.measure(cycles=16, droop=0.04, required=False, min_cycles=6)
        self.assertTrue(short["passed"])
        self.assertFalse(short["endurance_verified"])
        self.reject("crest_droop", droop=0.04)
        self.reject("crest_droop", cycles=24, required=False, droop=0.04)
        self.reject("oscillation", stop=110)
        for stop in (20, 72):
            out = self.measure(stop=stop)
            self.assertFalse(out["passed"])
            self.assertEqual(out["stability_failures"], ["min_cycles", "oscillation"])

    def test_drain_with_balanced_ledger_and_correct_words(self):
        for drain in (0.05, -0.05):
            out = self.reject("tank_drain", drain=drain)
            self.assertEqual(out["logic"]["word_errors"], 0)
            self.assertEqual(out["logic"]["bad_rails"], 0)
            self.assertLess(out["energy"]["residual_pct"], 0.1)
            self.assertLess(out["stability"]["residual_pct"], 0.1)
            self.assertAlmostEqual(out["stability"]["tank_drain_pct"], 5)

    def test_zero_dissipation_cannot_verify_tank_balance(self):
        def no_power(data, u):
            data["bat"] = np.zeros_like(u)
            data["i(vbat)"] = np.zeros_like(u)

        out = self.reject("tank_drain", drain=0, spoil=no_power)
        self.assertIsNone(out["stability"]["tank_drain_pct"])

    def test_raised_trough_with_unchanged_crest(self):
        def raised(data, u):
            wave = data["d_ck2"]
            data["d_ck2"] = np.where(
                (u > 72) & (wave < 0.9), 0.9 + 0.96 * (wave - 0.9), wave
            )

        out = self.reject("trough_droop", spoil=raised)
        self.assertAlmostEqual(out["stability"]["trough_droop_pct"], 4)

    def test_constant_data_phase_error_and_limit(self):
        out = self.reject("quadrature", phase=20)
        self.assertAlmostEqual(out["stability"]["quad_err_deg"], 20, places=3)
        self.assertTrue(self.measure(phase=20, quad_limit_deg=21)["passed"])
        self.reject("quadrature", cycles=22, required=False, phase=-20)

    def test_zero_load_on_all_four_phases_of_extracted_core(self):
        from virtual_lab import silicon
        from virtual_lab.engine import Netlist

        if not (DATA / silicon.ROW_DIR).exists():
            self.skipTest("no extracted row on this host")
        core = silicon.load_core(DATA)
        net = Netlist()
        silicon.emit_core(net, core, 1, [f"lf{k}" for k in range(4)], "all_zero")
        for gate in ("ld", "ldb"):
            switches = [line.split() for line in net.lines if line.startswith("M")]
            for k in range(4):
                loaded = [
                    d for _, d, g, s, *_ in switches if g == gate and s == f"s{k}_int"
                ]
                self.assertEqual(len(loaded), 18)
                self.assertTrue(
                    all(d.startswith(f"x{k}b") and d.endswith("z0h") for d in loaded)
                )

    def test_late_rail_word_and_phase_slip(self):
        def bad_rail(data, u):
            data["x0b01c0z1h"] = np.where(u > 108, 0.6, 0)

        def bad_word(data, u):
            data["x0b01c0z1h"] = np.where(u > 108, 1.8, 0)
            data["x0b01c0z0h"] = 1.8 - data["x0b01c0z1h"]

        def missing_edge(data, u):
            data["d_ck2"] = np.where((u > 108.9) & (u < 109.6), 0, data["d_ck2"])

        self.reject("rails", spoil=bad_rail)
        self.reject("words", spoil=bad_word)
        out = self.measure(spoil=missing_edge)
        self.assertFalse(out["passed"])
        self.assertIn("phase_slips", out["stability_failures"])


if __name__ == "__main__":
    unittest.main()
