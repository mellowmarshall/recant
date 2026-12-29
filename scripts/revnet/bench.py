import argparse
import hashlib
import json
import math
import statistics
import time
import weakref
from contextlib import nullcontext
from pathlib import Path

import torch
from torch import nn
from torch.nn import functional as F

WIDTH, HEADS, DEPTH, LENGTH, BATCH = 128, 4, 4, 64, 8
SEED, STEPS = 158, 1000
DATA = "86c4e6aa9db7c042ec79f339dcb96d42b0075e16b8fc2e86bf0ca57e2dc565ed"


def straight(x, value):
    return value.detach() + (x - x.detach())


def grid(x, scale=32768):
    return straight(x, (x.detach() * scale).round() / scale)


class BitLinear(nn.Linear):
    fit_rows = False

    def forward(self, x):
        w = self.weight
        with torch.no_grad():
            beta = w.abs().mean().clamp_min(1e-8)
            codes = (w / beta).round().clamp_(-1, 1)
            if self.fit_rows:
                beta = (w * codes).sum(1, keepdim=True) / codes.abs().sum(
                    1, keepdim=True
                ).clamp_min_(1)
            ternary = codes * beta
            scale = x.abs().amax(-1, keepdim=True).clamp_min_(1e-8) / 127
            quantized = (x / scale).round().clamp_(-128, 127) * scale
        return F.linear(straight(x, quantized), straight(w, ternary))


class FittedBitLinear(BitLinear):
    fit_rows = True


class Attention(nn.Module):
    def __init__(self, linear, lifting):
        super().__init__()
        self.qkv = linear(WIDTH, 3 * WIDTH, bias=False)
        self.out = linear(WIDTH, WIDTH, bias=False)
        self.lifting = lifting
        self.inverse_error = None
        size = WIDTH // HEADS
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
        q, k, v = self.qkv(x).view(batch, length, 3, HEADS, -1).permute(2, 0, 3, 1, 4)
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
        ctx.save_for_backward(a, b, *weights)
        return a, b

    @staticmethod
    def backward(ctx, da, db):
        a, b, *_ = ctx.saved_tensors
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
    def __init__(self, vocab, kind, depth=DEPTH):
        super().__init__()
        self.rev = kind != "baseline"
        linear = {"ternary": BitLinear, "fitted": FittedBitLinear}.get(kind, nn.Linear)
        self.embed = nn.Embedding(vocab, WIDTH)
        self.layers = nn.ModuleList()
        for _ in range(depth):
            f = nn.Sequential(nn.RMSNorm(WIDTH), Attention(linear, self.rev))
            g = nn.Sequential(
                nn.RMSNorm(WIDTH),
                linear(WIDTH, WIDTH * 2, bias=False),
                Clamp() if self.rev else nn.GELU(),
                linear(WIDTH * 2, WIDTH, bias=False),
            )
            self.layers.append(nn.ModuleList([f, g]))
        self.readout = nn.Sequential(
            nn.RMSNorm(WIDTH), nn.Linear(WIDTH, vocab, bias=False)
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


class Saved:
    def __init__(self, model):
        self.exclude = {
            x.untyped_storage().data_ptr()
            for x in (*model.parameters(), *model.buffers())
        }
        self.live = {}
        self.peak = 0

    def size(self):
        return sum(size for _, size in self.live.values())

    def pack(self, tensor):
        storage = tensor.untyped_storage()
        key = storage.data_ptr()
        if key in self.exclude:
            return tensor.detach()
        self.live.setdefault(key, [0, storage.nbytes()])[0] += 1
        self.peak = max(self.peak, self.size())

        def release():
            self.live[key][0] -= 1
            if self.live[key][0] == 0:
                del self.live[key]

        item = tensor.detach()
        weakref.finalize(item, release)
        return item


def loss(model, batch, **kwargs):
    logits = model(batch[:, :-1], **kwargs)
    return F.cross_entropy(logits.flatten(0, 1), batch[:, 1:].flatten())


def sample(tokens, split, rng):
    pos = torch.randint(split - LENGTH, (BATCH, 1), generator=rng)
    return tokens[pos + torch.arange(LENGTH + 1)]


def gradients(model, batch):
    loss(model, batch, cache=True).backward()
    reference = [p.grad.clone() for p in model.parameters()]
    model.zero_grad(set_to_none=True)
    return reference


def parity(model, reference):
    error = 0.0
    for p, target in zip(model.parameters(), reference, strict=True):
        torch.testing.assert_close(p.grad, target, atol=1e-6, rtol=0)
        error = max(error, (p.grad - target).abs().max().item())
    return error


def measure(kind, tokens, seed, depth):
    torch.random.default_generator.manual_seed(seed)
    model = Model(int(tokens.max()) + 1, kind, depth)
    rng = torch.Generator().manual_seed(seed)
    batch = sample(tokens, len(tokens) * 9 // 10, rng)
    if model.rev:
        for f, _ in model.layers:
            f[1].inverse_error = 0.0
        reference = gradients(model, batch)
        inverse = max(f[1].inverse_error for f, _ in model.layers)
        for f, _ in model.layers:
            f[1].inverse_error = None
    saved = Saved(model)
    with torch.autograd.graph.saved_tensors_hooks(saved.pack, lambda t: t):
        value = loss(model, batch, probe=model.rev)
        forward = saved.size()
        value.backward()
    if saved.live:
        raise RuntimeError("Live activations after backward")
    row = dict(
        kind=kind, seed=seed, depth=depth, forward_bytes=forward, peak_bytes=saved.peak
    )
    if model.rev:
        row.update(
            grad_max_abs=parity(model, reference),
            lifting_max_abs=inverse,
            reconstruction_max_abs=model.error,
        )
    print(row, flush=True)
    return row


def train(kind, tokens, steps, seed):
    torch.random.default_generator.manual_seed(seed)
    split = len(tokens) * 9 // 10
    valid = tokens[split:].unfold(0, LENGTH + 1, LENGTH)
    model = Model(int(tokens.max()) + 1, kind)
    opt = torch.optim.AdamW(model.parameters(), lr=0.002, betas=(0.9, 0.95))
    rng = torch.Generator().manual_seed(seed)
    parameters = sum(p.numel() for p in model.parameters())
    print(kind, "seed", seed, "parameters", parameters, flush=True)
    curve = []
    grad_error = None
    saved = Saved(model)
    elapsed = total = count = 0
    for step in range(1, steps + 1):
        batch = sample(tokens, split, rng)
        if model.rev and step == 1:
            reference = gradients(model, batch)
        opt.zero_grad(set_to_none=True)
        opt.param_groups[0]["lr"] = (
            0.002 * min(1, step / 25) * (0.55 + 0.45 * math.cos(math.pi * step / steps))
        )
        probe = model.rev and (step == 1 or step % 200 == 0 or step == steps)
        trace = step % 400 == 2
        hooks = (
            torch.autograd.graph.saved_tensors_hooks(saved.pack, lambda t: t)
            if trace
            else nullcontext()
        )
        start = time.perf_counter()
        with hooks:
            value = loss(model, batch, probe=probe)
            value.backward()
        if model.rev and step == 1:
            grad_error = parity(model, reference)
            del reference
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0, error_if_nonfinite=True)
        opt.step()
        if trace and saved.live:
            raise RuntimeError("Live activations after backward")
        if 2 < step < steps and step % 200 and not trace:
            elapsed += time.perf_counter() - start
            count += 1
        total += value.item()
        if step % 200 == 0 or step == steps:
            with torch.no_grad():
                val = sum(
                    loss(model, b).item() * len(b) for b in valid.split(32)
                ) / len(valid)
            row = dict(
                step=step,
                train_mean=total / step,
                val=val,
                ppl=math.exp(val),
                peak_bytes=saved.peak,
                max_diff=model.error if model.rev else None,
                ms=elapsed * 1000 / max(1, count),
            )
            curve.append(row)
            print(kind, seed, row, flush=True)
    return dict(
        kind=kind,
        seed=seed,
        parameters=parameters,
        depth=DEPTH,
        grad_max_abs=grad_error,
        curve=curve,
    )


if __name__ == "__main__":
    kinds = ("baseline", "ternary", "reversible-fp", "fitted")
    parser = argparse.ArgumentParser()
    parser.add_argument("input", type=Path)
    parser.add_argument("steps", nargs="?", type=int, default=STEPS)
    parser.add_argument("--seeds", nargs="+", type=int, default=[SEED])
    parser.add_argument(
        "--depths",
        nargs="+",
        type=int,
        default=[],
        help="Measure saved activations on the first batch at each depth",
    )
    parser.add_argument("--kinds", nargs="+", choices=kinds, default=kinds)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if args.steps < 1 or any(d < 1 for d in args.depths):
        parser.error("Steps and depths must be positive")
    if len(set(args.seeds)) != len(args.seeds):
        parser.error("Seeds must be distinct")
    if "+cpu" not in torch.__version__:
        raise RuntimeError("Use a CPU-only build of torch")
    torch.set_num_threads(2)
    torch.set_num_interop_threads(1)
    raw = args.input.read_bytes()
    if hashlib.sha256(raw).hexdigest() != DATA:
        raise ValueError(
            "Expected Tiny Shakespeare from karpathy/char-rnn, data/tinyshakespeare/input.txt"
        )
    vocab = {c: i for i, c in enumerate(sorted(set(raw)))}
    tokens = torch.tensor([vocab[c] for c in raw])
    start = time.perf_counter()
    sweep = [
        measure(kind, tokens, seed, depth)
        for seed in args.seeds
        for depth in args.depths
        for kind in args.kinds
    ]
    runs = [
        train(kind, tokens, args.steps, seed)
        for seed in args.seeds
        for kind in args.kinds
    ]
    summary = {}
    for kind in args.kinds:
        ppl = [r["curve"][-1]["ppl"] for r in runs if r["kind"] == kind]
        summary[kind] = dict(
            mean=statistics.mean(ppl),
            sample_std=statistics.stdev(ppl) if len(ppl) > 1 else None,
        )
    print("validation perplexity", summary)
    seconds = time.perf_counter() - start
    if args.json:
        result = dict(
            data_sha256=DATA,
            torch=torch.__version__,
            threads=torch.get_num_threads(),
            tokens=len(tokens),
            width=WIDTH,
            heads=HEADS,
            length=LENGTH,
            batch=BATCH,
            steps=args.steps,
            seeds=args.seeds,
            seconds=seconds,
            validation_ppl=summary,
            runs=runs,
            sweep=sweep,
        )
        args.json.write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    print("seconds", seconds)
