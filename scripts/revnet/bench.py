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
from torch.nn import functional as F

from bitops import projection_bitops
from model import DEPTH, HEADS, LENGTH, WIDTH, Model, modular_check
from quant import QUANTIZED


BATCH = 8
SEED, STEPS = 158, 1000
DATA = "86c4e6aa9db7c042ec79f339dcb96d42b0075e16b8fc2e86bf0ca57e2dc565ed"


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


def measure(kind, tokens, seed, depth, width=WIDTH, heads=HEADS):
    torch.random.default_generator.manual_seed(seed)
    model = Model(int(tokens.max()) + 1, kind, depth, width, heads)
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
    if kind == "w8a8":
        row["modular"] = modular_check(model, batch[:, :-1])
    print(row, flush=True)
    return row


def train(
    kind,
    tokens,
    steps,
    seed,
    depth=DEPTH,
    width=WIDTH,
    heads=HEADS,
    eval_every=200,
    eval_windows=None,
):
    torch.random.default_generator.manual_seed(seed)
    split = len(tokens) * 9 // 10
    valid = tokens[split:].unfold(0, LENGTH + 1, LENGTH)
    if eval_windows and eval_windows < len(valid):
        indices = torch.linspace(0, len(valid) - 1, eval_windows).round().long()
        valid = valid[indices]
    model = Model(int(tokens.max()) + 1, kind, depth, width, heads)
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
        if step % eval_every == 0 or step == steps:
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
        validation_targets=len(valid) * LENGTH,
        depth=depth,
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
    parser.add_argument(
        "--kinds",
        nargs="+",
        choices=("baseline", "reversible-fp", *QUANTIZED),
        default=kinds,
    )
    parser.add_argument("--d-model", type=int, default=WIDTH)
    parser.add_argument("--n-heads", type=int, default=HEADS)
    parser.add_argument("--layers", type=int, default=DEPTH)
    parser.add_argument("--data-sha256", default=DATA)
    parser.add_argument("--eval-every", type=int, default=200)
    parser.add_argument(
        "--eval-windows",
        type=int,
        help="Evenly sample this many validation windows, default all",
    )
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if min(args.d_model, args.n_heads, args.layers, args.eval_every) < 1:
        parser.error("Model dimensions and evaluation interval must be positive")
    if args.eval_windows is not None and args.eval_windows < 1:
        parser.error("Validation window count must be positive")
    if args.d_model % (args.n_heads * 2):
        parser.error("Each head needs an even number of channels")
    if "mxfp4" in args.kinds and args.d_model % 32:
        parser.error("MXFP4 needs a multiple of 32 channels")
    if args.steps < 1 or any(d < 1 for d in args.depths):
        parser.error("Steps and depths must be positive")
    if len(set(args.seeds)) != len(args.seeds):
        parser.error("Seeds must be distinct")
    if "+cpu" not in torch.__version__:
        raise RuntimeError("Use a CPU-only build of torch")
    torch.set_num_threads(2)
    torch.set_num_interop_threads(1)
    raw = args.input.read_bytes()
    if hashlib.sha256(raw).hexdigest() != args.data_sha256:
        raise ValueError("Input hash mismatch. Default corpus is Tiny Shakespeare.")
    vocab = {c: i for i, c in enumerate(sorted(set(raw)))}
    if len(raw) // 10 <= LENGTH:
        parser.error("Corpus too short for validation")
    tokens = torch.frombuffer(bytearray(raw), dtype=torch.uint8).long()
    tokens = torch.tensor([vocab.get(i, -1) for i in range(256)])[tokens]
    start = time.perf_counter()
    sweep = [
        measure(kind, tokens, seed, depth, args.d_model, args.n_heads)
        for seed in args.seeds
        for depth in args.depths
        for kind in args.kinds
    ]
    runs = [
        train(
            kind,
            tokens,
            args.steps,
            seed,
            args.layers,
            args.d_model,
            args.n_heads,
            args.eval_every,
            args.eval_windows,
        )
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
            data_sha256=args.data_sha256,
            torch=torch.__version__,
            threads=torch.get_num_threads(),
            tokens=len(tokens),
            width=args.d_model,
            heads=args.n_heads,
            layers=args.layers,
            eval_every=args.eval_every,
            eval_windows=args.eval_windows,
            length=LENGTH,
            batch=BATCH,
            steps=args.steps,
            seeds=args.seeds,
            seconds=seconds,
            validation_ppl=summary,
            projection_cost={
                kind: projection_bitops(kind, args.d_model, args.layers)
                for kind in args.kinds
            },
            runs=runs,
            sweep=sweep,
        )
        args.json.write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    print("seconds", seconds)
