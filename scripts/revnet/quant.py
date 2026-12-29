import torch
from torch import nn
from torch.nn import functional as F

INTEGER = {"w8a8": (127, 127), "w4a8": (7, 127), "w4a4": (7, 7)}
QUANTIZED = (*INTEGER, "mxfp4", "w2a8", "ternary", "fitted")


def straight(x, value):
    return value.detach() + (x - x.detach())


def grid(x, scale=32768):
    return straight(x, (x.detach() * scale).round() / scale)


def symmetric(x, limit):
    scale = x.abs().amax(-1, keepdim=True).clamp_min_(1e-8) / limit
    return (x / scale).round().clamp_(-limit, limit) * scale


def mxfp4(x):
    blocks = x.unflatten(-1, (-1, 32))
    maximum = blocks.abs().amax(-1, keepdim=True)
    exponent = torch.frexp(maximum).exponent
    exponent = torch.where(maximum == 0, -127, exponent - 3).clamp_(-127, 127)
    scale = torch.exp2(exponent.float())
    normalized = blocks / scale
    magnitude = normalized.abs()
    unit = torch.where(magnitude < 2, 0.5, torch.where(magnitude < 4, 1.0, 2.0))
    rounded = (normalized / unit).round() * unit
    return (rounded.clamp_(-6, 6) * scale).reshape_as(x)


def low_bit_weights(w, kind):
    if kind == "w2a8":
        scale = w.abs().mean(-1, keepdim=True).clamp_min_(1e-8)
        codes = (w / scale).round().clamp_(-2, 1)
        divisor = codes.square().sum(-1, keepdim=True)
    else:
        scale = w.abs().mean().clamp_min(1e-8)
        codes = (w / scale).round().clamp_(-1, 1)
        if kind == "ternary":
            return codes * scale
        divisor = codes.abs().sum(-1, keepdim=True)
    scale = (w * codes).sum(-1, keepdim=True) / divisor.clamp_min_(1)
    return codes * scale


@torch.no_grad()
def quantize(w, x, kind):
    if kind == "mxfp4":
        return mxfp4(w), mxfp4(x)
    if kind in INTEGER:
        weight_limit, activation_limit = INTEGER[kind]
        return symmetric(w, weight_limit), symmetric(x, activation_limit)
    if kind in ("w2a8", "ternary", "fitted"):
        return low_bit_weights(w, kind), symmetric(x, 127)
    raise ValueError(kind)


class QuantLinear(nn.Linear):
    def __init__(self, *args, kind, **kwargs):
        super().__init__(*args, **kwargs)
        self.kind = kind

    def forward(self, x):
        w, a = quantize(self.weight, x, self.kind)
        return F.linear(straight(x, a), straight(self.weight, w), self.bias)
