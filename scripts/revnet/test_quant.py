import unittest

import torch

from bench import gradients, loss, parity
from bitops import projection_bitops
from model import LENGTH, Model, modular_check
from quant import INTEGER, QUANTIZED, QuantLinear, quantize


class Quantization(unittest.TestCase):
    def test_integer_limits_and_independent_scales(self):
        for kind, (wmax, amax) in INTEGER.items():
            with self.subTest(kind=kind):
                w = torch.tensor([[-wmax, -1.5, 0.5, wmax], [0, 2, -2, 0]])
                x = torch.tensor([[[amax, -amax, -2.5, 1.5], [0, -4, 0, 4]]])
                weight, activation = quantize(w, x, kind)
                self.assertEqual(weight.tolist(), [[-wmax, -2, 0, wmax], [0, 2, -2, 0]])
                self.assertEqual(
                    activation.tolist(), [[[amax, -amax, -2, 2], [0, -4, 0, 4]]]
                )

    def test_shift_and_fitted_codes(self):
        for kind, row in [("w2a8", [-2, -1, 0, 1]), ("fitted", [-1, 1, 0, 0])]:
            w = torch.tensor([row, [2 * x for x in row], [0] * 4], dtype=torch.float32)
            weight, activation = quantize(w, torch.zeros_like(w), kind)
            self.assertTrue(torch.equal(weight, w))
            self.assertEqual(activation.count_nonzero(), 0)

    def test_mx_block_scales_saturation_and_even_ties(self):
        codes = [0, 0.5, 1, 1.5, 2, 3, 4, 6]
        x = torch.tensor(codes + [0.25, 0.75, 1.25, 1.75, 2.5, 3.5, 5, 7.99])
        expected = torch.tensor(codes + [0, 1, 1, 2, 2, 4, 4, 6])

        def blocks(v):
            b = torch.cat([v, -v])
            return torch.cat([b, b * 0.125, b * 8, torch.zeros_like(b)])[None, :]

        weight, activation = quantize(blocks(x), blocks(x).unsqueeze(0), "mxfp4")
        self.assertTrue(torch.equal(weight, blocks(expected)))
        self.assertTrue(torch.equal(activation[0], blocks(expected)))

    def test_ste_uses_quantized_operands(self):
        torch.random.default_generator.manual_seed(0)
        for kind in QUANTIZED:
            with self.subTest(kind=kind):
                layer = QuantLinear(32, 8, bias=False, kind=kind)
                x = torch.randn(4, 32, requires_grad=True)
                weight, activation = quantize(layer.weight, x, kind)
                y = layer(x)
                torch.testing.assert_close(y, activation @ weight.T)
                upstream = torch.randn_like(y)
                y.backward(upstream)
                torch.testing.assert_close(layer.weight.grad, upstream.T @ activation)
                torch.testing.assert_close(x.grad, upstream @ weight)

    def test_lifting_coupling_and_gradients(self):
        torch.random.default_generator.manual_seed(1)
        batch = torch.arange(2 * (LENGTH + 1)).reshape(2, -1) % 23
        for kind in ("reversible-fp", *QUANTIZED):
            with self.subTest(kind=kind):
                model = Model(23, kind, depth=3, width=32, heads=2)
                for f, _ in model.layers:
                    f[1].inverse_error = 0.0
                reference = gradients(model, batch)
                loss(model, batch, probe=True).backward()
                self.assertLessEqual(parity(model, reference), 1e-6)
                self.assertEqual(model.error, 0)
                for f, _ in model.layers:
                    self.assertEqual(f[1].inverse_error, 0)
                if kind == "w8a8":
                    result = modular_check(model, batch[:, :-1])
                    self.assertGreater(result["wraps"], 0)
                    self.assertEqual(result["mismatches"], 0)

    def test_projection_counts_and_scale_storage(self):
        n = 8 * 32**2
        for kind, w, a in [("w8a8", 8, 8), ("w4a8", 4, 8), ("w4a4", 4, 4)]:
            cost = projection_bitops(kind, 32, 1)
            self.assertEqual(cost["macs"], n)
            self.assertEqual(cost["partial_products"], 2 * n * w * a)
            self.assertEqual(cost["weight_bits"], n * w + 7 * 32 * 32)
            self.assertEqual(cost["activation_bits"], 5 * 32 * a + 4 * 32)
            self.assertEqual(cost["register_bits"], 2 * n * a)
        mx = projection_bitops("mxfp4", 32, 1)
        self.assertEqual(mx["weight_bits"], (n // 32) * (32 * 4 + 8))
        self.assertEqual(mx["accumulator_slices"], n * 14 + n // 32 * 32)
        self.assertEqual(mx["activation_bits"], 5 * (32 * 4 + 8))
        ternary = projection_bitops("fitted", 32, 1)
        two = projection_bitops("w2a8", 32, 1)
        self.assertEqual(ternary["partial_products"], 0)
        self.assertEqual(two["partial_products"], 0)
        self.assertEqual(ternary["accumulator_slices"], n * 13 + 2 * 32**2)
        self.assertEqual(two["accumulator_slices"], ternary["accumulator_slices"] + n)
        self.assertLess(ternary["bit_ops"], two["bit_ops"])
