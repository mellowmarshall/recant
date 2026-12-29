import json
import math
import subprocess
import sys
import unittest
from fractions import Fraction

from scripts.packings.constructions import polynomial, schoolbook
from scripts.packings.energy import crossover
from scripts.packings.linear import Tap
from scripts.packings.photonic import Receiver, detect, field, quantize
from scripts.packings.proof import prove
from scripts.packings.search import frontier


def command(*args):
    return subprocess.run(
        [sys.executable, "-W", "error", "-m", "scripts.packings", *args],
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
        self.assertGreater(r.variance(2), r.variance(0))
        self.assertGreater(r.variance(0), 0)
        self.assertAlmostEqual(field(1, math.pi, 0.5, 0).real, -1.5)

    def test_energy_and_strict_crossover(self):
        prices = self.tiles[4]["short"]["energy"]
        self.assertEqual(
            prices["word_add"]["beats_at_ratio"],
            {"schoolbook": ">149/16", "Strassen": "always"},
        )
        self.assertEqual(prices["word_add"]["fJ"]["63.60/1.070"], 3263.59)
        self.assertEqual(crossover(64, 144, 64, 48), "never")
        self.assertEqual(crossover(64, 48, 49, 198), "<10")
        self.assertGreater(
            prices["adder_cnot_8"]["fJ"]["30"], prices["forward_bit_add_8"]["fJ"]["30"]
        )

    def test_cli_replay_and_reject_invalid_trials(self):
        run = command(
            "--size", "4", "--seed", str(self.report["seed"]), "--trials", "3"
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(
            json.loads(run.stdout)["tiles"], {"4": self.report["tiles"]["4"]}
        )
        bad = command("--trials", "0")
        self.assertNotEqual(bad.returncode, 0)
        self.assertIn("trials must be positive", bad.stderr)
