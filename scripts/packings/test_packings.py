import csv
import json
import math
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from fractions import Fraction

from scripts.packings.constructions import polynomial, schoolbook
from scripts.packings.energy import crossover
from scripts.packings.fixed import execute, extremes, layout, multiply
from scripts.packings.linear import Linear, Tap
from scripts.packings.reversible import linear, replay
from scripts.packings.short_schedule import short_schedule
from scripts.packings.photonic import (
    Receiver,
    detect,
    field,
    noise_report,
    quantize,
    samples,
    simulate,
)
from scripts.packings.proof import prove
from scripts.packings.search import frontier


def command(*args):
    return subprocess.run(
        [sys.executable, "-B", "-W", "error", "-m", "scripts.packings", *args],
        text=True,
        capture_output=True,
        timeout=240,
    )


class PackingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        run = command("--trials", "3")
        if run.returncode:
            raise RuntimeError(run.stderr)
        cls.report = json.loads(run.stdout)
        cls.tiles = {
            int(n): {r["scheme"]: r for r in rows}
            for n, rows in cls.report["tiles"].items()
        }

    def test_all_circuits_proved_and_replayed(self):
        self.assertEqual(
            {n: len(rows) for n, rows in self.tiles.items()}, {4: 11, 8: 17}
        )
        for n, rows in self.tiles.items():
            for r in rows.values():
                self.assertEqual(r["entries_checked"], n**6)
                self.assertEqual(r["max_rational_residual"], "0")
                for f in r["fixed"].values():
                    self.assertEqual(f["guarded_mismatches"], 0)
                    self.assertEqual(f["entries"], 7 * n * n)
                    self.assertGreater(f["narrow_mismatches"], 0)
                    self.assertEqual(f["adder_cnot"], 2 * f["adder_toffoli"])
                    self.assertEqual(
                        f["total_cnot"],
                        f["adder_cnot"] + f["copy_cnot"] + f["multiplier_cnot"],
                    )
                self.assertEqual(
                    {(m["input_bits"], m["sigma"]) for m in r["mzi"]},
                    {(8, 0.001), (8, 0.01), (16, 0.001), (16, 0.01)},
                )
                for m in r["mzi"]:
                    self.assertLessEqual(m["min_snr_db"], m["snr_db"])
                    self.assertAlmostEqual(
                        m["enob_loss"] * 20 * math.log10(2), m["loss_db"]
                    )

    def test_known_counts_and_guard_width(self):
        for n, rows in self.tiles.items():
            levels = n.bit_length() - 1
            for name, rank, adds in (
                ("schoolbook", n**3, n * n * (n - 1)),
                ("Strassen", 7**levels, 6 * (7**levels - 4**levels)),
                ("Winograd", 7**levels, 5 * (7**levels - 4**levels)),
            ):
                self.assertEqual((rows[name]["rank"], rows[name]["adds"]), (rank, adds))
            for bits in (8, 16):
                f = rows["schoolbook"]["fixed"][str(bits)]
                self.assertEqual(f["accumulator_bits"], 2 * bits + levels)
                self.assertEqual(f["observed_peak_abs"], n * 2 ** (2 * bits - 2))
                self.assertEqual(
                    f["adder_cnot"], 8 * (2 * bits + levels) * n * n * (n - 1)
                )
                self.assertEqual(
                    f["multiplier_toffoli"],
                    8 * n**3 * sum(range(bits + 1, 2 * bits + 1)),
                )
            self.assertEqual(rows["polynomial"]["max_denominator"], n)
            self.assertEqual(rows["polynomial"]["max_abs_w"], f"1/{n}")
            self.assertEqual(rows["polynomial"]["frobenius_product_squared"], str(n**9))
            self.assertTrue(all(m["loss_db"] == 0 for m in rows["schoolbook"]["mzi"]))

    def test_search_and_composition(self):
        four, eight = self.tiles[4], self.tiles[8]
        for name in ("accurate", "sparse", "shear", "short"):
            self.assertEqual(four[name]["rank"], 48)
            for inner in ("Strassen", "Winograd"):
                child = eight[f"{name} x {inner}"]
                self.assertEqual(child["rank"], 336)
                self.assertEqual(child["max_denominator"], 2)
        self.assertEqual(four["short"]["adds"], 197)
        self.assertEqual(four["accurate"]["frobenius_product"], 1440)
        self.assertLess(
            four["shear"]["frobenius_product"], four["sparse"]["frobenius_product"]
        )
        self.assertLess(
            int(four["shear"]["unit_box_amplification_bound"]),
            int(four["sparse"]["unit_box_amplification_bound"]),
        )
        points = [(r["rank"], r["adds"]) for r in four.values()]
        self.assertEqual(
            {p for p, keep in zip(points, frontier(points)) if keep},
            {(64, 48), (56, 88), (49, 165), (48, 197)},
        )

    def test_proof_detects_tiny_spurious_monomial(self):
        tile = schoolbook(4)
        d = 1 << 90
        tile.w.denominator = d
        tile.w.outputs = [t.times(d) for t in tile.w.outputs]
        tile.w.outputs[-1] = tile.w.combine(tile.w.outputs[-1], Tap(0))
        self.assertEqual(prove(tile), (4096, Fraction(1, d)))
        tile.w.denominator = 3
        with self.assertRaises(ValueError):
            prove(tile)
        tile = polynomial()
        tile.u.outputs[0] = Tap(0, 1.0)
        with self.assertRaises(TypeError):
            prove(tile)

    def test_receiver_and_input_limits(self):
        self.assertEqual(quantize([-1, 0.5, 1], 8), [-128, 64, 127])
        r = Receiver()
        bright = field(1, 0, 0, 0.01)
        dark = field(0, 0, 0, 0.01)
        self.assertAlmostEqual(abs(bright) ** 2 / abs(dark) ** 2, 1e4)
        self.assertAlmostEqual(detect(bright, -bright, r, 0), -1)
        self.assertAlmostEqual(detect(dark, dark, r, 0), 1e-4)
        self.assertAlmostEqual(detect(dark, dark.conjugate(), r, 0), -1e-4)
        self.assertGreater(r.variance(2), r.variance(0))
        self.assertGreater(r.variance(0), 0)
        self.assertAlmostEqual(field(1, math.pi, 0.5, 0).real, -1.5)

    def test_schoolbook_reference_is_order_independent(self):
        source = list(samples(2, 4, 17))
        cases = [(quantize(a, 8), quantize(b, 8)) for a, b, _ in source]
        targets = [c for _, _, c in source]
        rows = [
            {
                "scheme": name,
                "mzi": {
                    (8, 0.01): simulate(tile, cases, targets, 8, 0.01, 18, Receiver())
                },
            }
            for name, tile in (
                ("polynomial", polynomial()),
                ("schoolbook", schoolbook(2)),
            )
        ]
        noise_report(rows)
        self.assertEqual(rows[1]["mzi"][0]["loss_db"], 0)
        self.assertGreater(rows[0]["mzi"][0]["loss_db"], 0)

    def test_output_shift_and_zero_second_operand(self):
        plane = Linear(1)
        wire = plane.combine(Tap(0), Tap(0, 0))
        plane.finish([wire.times(2)])
        self.assertEqual(execute(plane, [-3], 4), ([-6], 6))
        counts = Counter()
        wires = [[1, 0, 1, 1]]
        self.assertEqual(linear(plane, wires, 4, counts), [[0, 1, 0, 1]])
        self.assertEqual(counts["copy_cnot"], 4)
        linear(plane, wires, 4, counts, True)
        self.assertEqual(wires, [[1, 0, 1, 1]])

    def test_energy_and_strict_crossover(self):
        for n, name, threshold, first, mcnot in (
            (4, "short", ">1427/8", 42, 99840),
            (8, "short x Winograd", ">6295/44", 37, 927360),
            (8, "accurate x Strassen", ">4261/22", 32, 698880),
        ):
            row = self.tiles[n][name]
            self.assertEqual(row["first_win_bits"]["schoolbook_total_gates"], first)
            self.assertGreaterEqual(
                row["first_win_bits"]["schoolbook_both_gate_types"], first
            )
            self.assertEqual(
                row["energy"]["8"]["bit_add_break_even_vs_schoolbook"], threshold
            )
            self.assertEqual(row["energy"]["8"]["multiplier_cnot"], mcnot)
            for bits in ("8", "16"):
                cost = row["energy"][bits]
                base = self.tiles[n]["schoolbook"]["energy"][bits]
                for k in ("total_cnot", "total_toffoli"):
                    self.assertGreater(cost[k], base[k])
                    self.assertEqual(cost[k], row["fixed"][bits][k])
                self.assertAlmostEqual(cost["cnot_fJ"], cost["total_cnot"] * 1.07)
                self.assertAlmostEqual(
                    cost["equal_gate_fJ"], cost["total_gates"] * 1.07
                )
                self.assertGreater(cost["bit_add_delta_vs_schoolbook_at_30"], 0)
        self.assertEqual(crossover(64, 144, 64, 48), "never")
        self.assertEqual(crossover(64, 48, 49, 198), "<10")

    def test_width_boundary_with_gate_replay(self):
        for bits in (41, 42):
            cases = list(extremes(4, bits))
            expected = [multiply(a, b, 4) for a, b in cases]
            totals = []
            for tile in (schoolbook(4), short_schedule()):
                counts = replay(tile, bits, layout(tile, bits), cases, expected)
                totals.append(counts["total_cnot"] + counts["total_toffoli"])
            self.assertEqual(totals[1] < totals[0], bits == 42)

    def test_workspace_and_frontiers(self):
        for n, rows in self.tiles.items():
            for r in rows.values():
                self.assertEqual(set(r["energy"]), {"8", "16", "24", "32", "48", "64"})
                for b, entry in r["energy"].items():
                    io = n * n * (4 * int(b) + n.bit_length() - 1)
                    self.assertEqual(
                        entry["workspace_bits"], entry["ancilla_bits"] + io
                    )
                    self.assertGreaterEqual(
                        entry["ancilla_bits"],
                        r["rank"] * (entry["left_bits"] + entry["right_bits"]),
                    )
            self.assertTrue(rows["schoolbook"]["energy"]["8"]["pareto_gates"])
            self.assertFalse(rows["polynomial"]["pareto_exact"])
            self.assertFalse(rows["polynomial"]["pareto_with_noise"])
        self.assertEqual(
            self.tiles[4]["schoolbook"]["fixed"]["8"]["ancilla_bits"],
            64 * 16 + 49 * 18 + 1,
        )

    def test_cli_replay_and_reject_invalid_trials(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "results.csv"
            run = command(
                "--size",
                "4",
                "--seed",
                str(self.report["seed"]),
                "--trials",
                "3",
                "--csv",
                str(path),
            )
            self.assertEqual(run.returncode, 0, run.stderr)
            with path.open(newline="", encoding="utf-8") as csvfile:
                rows = list(csv.DictReader(csvfile))
        self.assertEqual(len(rows), 11 * 6)
        for r in rows:
            sample = self.tiles[4][r["scheme"]]
            bits = r["input_bits"]
            self.assertEqual(
                int(r["total_gates"]), sample["energy"][bits]["total_gates"]
            )
            self.assertEqual(bool(r["mzi_0.01_snr_db"]), bits in ("8", "16"))
        self.assertEqual(
            json.loads(run.stdout)["tiles"], {"4": self.report["tiles"]["4"]}
        )
        bad = command("--trials", "0")
        self.assertNotEqual(bad.returncode, 0)
        self.assertIn("trials must be positive", bad.stderr)
