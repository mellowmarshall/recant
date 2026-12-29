from dataclasses import dataclass
from math import acos, cos, log10, sin, sqrt
from random import Random

from .fixed import multiply

DB_PER_BIT = 20 * log10(2)


@dataclass(frozen=True)
class Receiver:
    extinction_db: float = 30.0
    watts_per_arm: float = 1e-3
    bandwidth_hz: float = 11.2e9
    responsivity_a_w: float = 0.8
    dark_a: float = 1e-8
    tia_a_per_sqrt_hz: float = 15e-12
    charge_c: float = 1.602176634e-19

    def variance(self, power):
        current = self.watts_per_arm * self.responsivity_a_w
        shot = 2 * self.charge_c * (current * power + 2 * self.dark_a)
        thermal = 2 * self.tia_a_per_sqrt_hz**2
        return self.bandwidth_hz * (shot + thermal) / (2 * current) ** 2


def field(value, phase, gain, leakage):
    angle = acos(value) + phase
    return complex(cos(angle), leakage * sin(angle)) * (1 + gain)


def detect(x, y, receiver, normal):
    signal = (x * y.conjugate()).real
    variance = receiver.variance(abs(x) ** 2 + abs(y) ** 2)
    return signal + normal * sqrt(variance)


def samples(n, trials, seed):
    generator = Random(seed)
    for _ in range(trials):
        a, b = ([generator.random() * 2 - 1 for _ in range(n * n)] for _ in range(2))
        yield a, b, multiply(a, b, n)


def quantize(row, bits):
    half = 1 << (bits - 1)
    return [min(half - 1, max(-half, round(x * half))) for x in row]


def dot(row, values):
    return sum(x * values[i] for i, x in row.items())


def snr(signal, error):
    return 10 * log10(signal / error)


def simulate(tile, cases, targets, bits, sigma, seed, receiver):
    u, v, w = (p.rows() for p in tile.planes)
    lanes = [
        (a, b, sum(map(abs, a.values())), sum(map(abs, b.values())))
        for a, b in zip(u, v)
    ]
    divisor = tile.u.denominator * tile.v.denominator * tile.w.denominator
    half = 1 << (bits - 1)
    leakage = 10 ** (-receiver.extinction_db / 20)
    rng = Random(seed)
    signal = error = 0.0
    trial_snr = []
    for (a, b), truth in zip(cases, targets, strict=True):
        products = []
        for left, right, s, t in lanes:
            x = field(
                dot(left, a) / (s * half),
                rng.gauss(0, sigma),
                rng.gauss(0, sigma),
                leakage,
            )
            y = field(
                dot(right, b) / (t * half),
                rng.gauss(0, sigma),
                rng.gauss(0, sigma),
                leakage,
            )
            products.append(s * t * detect(x, y, receiver, rng.gauss(0, 1)) / divisor)
        power = sum(x * x for x in truth)
        residual = sum(
            (dot(row, products) - target) ** 2 for row, target in zip(w, truth)
        )
        signal += power
        error += residual
        trial_snr.append(snr(power, residual))
    return snr(signal, error), trial_snr


def noise_report(rows):
    schoolbook = next(row for row in rows if row["scheme"] == "schoolbook")
    reference = schoolbook["mzi"]
    for row in rows:
        row["mzi"] = [
            noise_metrics(bits, sigma, run, reference[bits, sigma])
            for (bits, sigma), run in row["mzi"].items()
        ]


def noise_metrics(bits, sigma, run, reference):
    db, trials = run
    base_db, base = reference
    worst = max(before - after for before, after in zip(base, trials, strict=True))
    return {
        "input_bits": bits,
        "sigma": sigma,
        "snr_db": db,
        "min_snr_db": min(trials),
        "loss_db": base_db - db,
        "enob_loss": (base_db - db) / DB_PER_BIT,
        "max_paired_loss_db": worst,
        "max_paired_enob_loss": worst / DB_PER_BIT,
    }
