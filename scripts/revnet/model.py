import math
from functools import partial

import torch
from torch import nn
from torch.nn import functional as F

from quant import QUANTIZED, QuantLinear, grid


WIDTH, HEADS, DEPTH, LENGTH = 128, 4, 4, 64


class Attention(nn.Module):
    def __init__(self, linear, lifting, width, heads):
        super().__init__()
        self.qkv = linear(width, 3 * width, bias=False)
        self.out = linear(width, width, bias=False)
        self.lifting = lifting
        self.heads = heads
        self.inverse_error = None
        size = width // heads
        angle = torch.outer(
            torch.arange(LENGTH), 10000 ** (-torch.arange(0, size, 2) / size)
        )
        flip = torch.where(angle.cos() < 0, -1, 1)
        reduced = angle - (flip < 0) * math.pi
        self.register_buffer("flip", flip)
        self.register_buffer(
            "p", grid((reduced / 2).tan(), 256) if lifting else angle.cos()
        )
        self.register_buffer("q", grid(reduced.sin(), 256) if lifting else angle.sin())

    def rotate(self, z):
        x, y = z.chunk(2, -1)
        if self.lifting:
            x, y = grid(x, 256) * self.flip, grid(y, 256) * self.flip
            x = x - grid(y * self.p, 256)
            y = y + grid(x * self.q, 256)
            x = x - grid(y * self.p, 256)
            if self.inverse_error is not None:
                with torch.no_grad():
                    u = x + grid(y * self.p, 256)
                    v = y - grid(u * self.q, 256)
                    u = u + grid(v * self.p, 256)
                    restored = torch.cat((u * self.flip, v * self.flip), -1)
                    error = (restored - grid(z, 256)).abs().max().item()
                    if not math.isfinite(error):
                        raise RuntimeError("Nonfinite lifting error")
                    self.inverse_error = max(self.inverse_error, error)
        else:
            x, y = x * self.p - y * self.q, y * self.p + x * self.q
        return torch.cat((x, y), -1)

    def forward(self, x):
        batch, length, _ = x.shape
        q, k, v = (
            self.qkv(x).view(batch, length, 3, self.heads, -1).permute(2, 0, 3, 1, 4)
        )
        z = F.scaled_dot_product_attention(
            self.rotate(q), self.rotate(k), v, is_causal=True
        )
        return self.out(z.transpose(1, 2).reshape_as(x))


class Clamp(nn.Module):
    def forward(self, x):
        return grid(x, 32).clamp(-128 / 32, 127 / 32).relu()


def advance(a, b, layers):
    for f, g in layers:
        a = a + grid(f(b))
        b = b + grid(g(a))
    return a, b


def undo(fn, source, dest, grad):
    with torch.enable_grad():
        x = source.detach().requires_grad_()
        delta = grid(fn(x))
        dx, *dw = torch.autograd.grad(delta, (x, *fn.parameters()), grad)
    return dest - delta, dx, dw


class Reconstruct(torch.autograd.Function):
    @staticmethod
    def forward(ctx, x, layers, probe, *weights):
        ctx.layers = layers
        ctx.probe = probe
        a, b = advance(x, x, layers)
        ctx.versions = tuple(p._version for p in weights)
        ctx.save_for_backward(a, b)
        return a, b

    @staticmethod
    def backward(ctx, da, db):
        if ctx.versions != tuple(p._version for p in ctx.layers.parameters()):
            raise RuntimeError("Weights changed before reconstruction")
        a, b = ctx.saved_tensors
        grads = []
        for i in reversed(range(len(ctx.layers))):
            f, g = ctx.layers[i]
            b, extra, dg = undo(g, a, b, db)
            da = da + extra
            a, extra, df = undo(f, b, a, da)
            db = db + extra
            grads.append(df + dg)
            if ctx.probe:
                ctx.probe(i, a, b)
        return da + db, None, None, *(v for layer in reversed(grads) for v in layer)


class Model(nn.Module):
    def __init__(self, vocab, kind, depth=DEPTH, width=WIDTH, heads=HEADS):
        super().__init__()
        self.rev = kind != "baseline"
        if kind not in ("baseline", "reversible-fp", *QUANTIZED):
            raise ValueError(kind)
        linear = partial(QuantLinear, kind=kind) if kind in QUANTIZED else nn.Linear
        self.embed = nn.Embedding(vocab, width)
        self.layers = nn.ModuleList()
        for _ in range(depth):
            f = nn.Sequential(
                nn.RMSNorm(width), Attention(linear, self.rev, width, heads)
            )
            g = nn.Sequential(
                nn.RMSNorm(width),
                linear(width, width * 2, bias=False),
                Clamp() if self.rev else nn.GELU(),
                linear(width * 2, width, bias=False),
            )
            self.layers.append(nn.ModuleList([f, g]))
        self.readout = nn.Sequential(
            nn.RMSNorm(width), nn.Linear(width, vocab, bias=False)
        )
        self.error = 0.0

    def forward(self, tokens, probe=False, cache=False):
        x = self.embed(tokens)
        if self.rev:
            x = grid(x)

            def measure(i, a, b):
                z = grid(self.embed(tokens))
                u, v = advance(z, z, self.layers[:i])
                error = torch.maximum((a - u).abs(), (b - v).abs()).max().item()
                assert math.isfinite(error)
                self.error = max(self.error, error)

            if cache or not torch.is_grad_enabled():
                a, b = advance(x, x, self.layers)
            else:
                a, b = Reconstruct.apply(
                    x,
                    self.layers,
                    measure if probe else None,
                    *self.layers.parameters(),
                )
            x = (a + b) / 2
        else:
            for f, g in self.layers:
                x = x + f(x)
                x = x + g(x)
        return self.readout(x)


@torch.no_grad()
def modular_check(model, tokens):
    scale = 1 << 14
    wraps = 0

    def wrap(x):
        return (x + 32768).remainder(65536) - 32768

    def update(dest, source, fn, sign):
        nonlocal wraps
        delta = (fn(source.float() / scale) * scale).round()
        if not delta.isfinite().all():
            raise RuntimeError("Nonfinite fixed-point delta")
        total = dest + sign * delta.long()
        result = wrap(total)
        if sign == 1:
            wraps += (result != total).sum().item()
        return result

    a = b = wrap((model.embed(tokens) * scale).round().long())
    inputs = []
    for f, g in model.layers:
        inputs.append((a, b))
        a = update(a, b, f, 1)
        b = update(b, a, g, 1)
    for (f, g), (u, v) in zip(reversed(model.layers), reversed(inputs), strict=True):
        b = update(b, a, g, -1)
        a = update(a, b, f, -1)
        if not torch.equal(u, a) or not torch.equal(v, b):
            raise RuntimeError("Fixed-point coupling did not invert")
    return dict(
        bits=16,
        fractional_bits=14,
        wraps=wraps,
        checked=2 * a.numel() * len(inputs),
        mismatches=0,
    )
