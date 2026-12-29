import argparse
import hashlib
import tempfile
import time
from pathlib import Path

import numpy as np

from spice import Spice, digest


def geometry(kind, width, process):
    if process == "asap7":
        return f"{kind}mos_lvt l=2e-8 nfin=2"
    area = width * 0.48
    edge = 2 * (width + 0.48)
    return (
        f"{kind}mos_3p3 w={width:g}u l=0.28u ad={area:g}p as={area:g}p"
        f" pd={edge:g}u ps={edge:g}u"
    )


def integral(c, step):
    increments = 0.5 * step * (c[1:] + c[:-1])
    return np.r_[0.0, np.cumsum(increments)]


def sweep(spice, model, n, step, start):
    gf = spice.process == "gf180"
    name = "m1" if gf else "n1"
    sign = -1 if model.startswith("p") else 1
    fields = ["id" if gf else "ids", "gds", "qg", "qd", "qs"]
    if gf:
        fields.extend(["cgdo", "cgso", "capbd", "capbs"])
    saved = " ".join(f"@{name}[{k}]" for k in fields)
    device = f"{name} d g s 0 {model}"
    circuit = f"Vd d 0 0\nVg g 0 0\nVs s 0 0\n{device}"
    grid = start + step * np.arange(n)
    low, high = sign * grid[0], sign * (grid[-1] + step * 0.1)
    axis = f"{low:.12g} {high:.12g} {sign * step:.12g}"
    commands = [f"save v(g) v(d) v(s) {saved}"]
    for value in sign * grid:
        commands.extend(
            [
                f"alter Vs = {value:.12g}",
                f"dc Vd {axis} Vg {axis}",
                "write out.raw all",
                "set appendwrite",
                "destroy $curplot",
            ]
        )
    plots = spice.run(circuit, "\n".join(commands))
    if len(plots) != n:
        raise ValueError("incomplete source sweep")

    def read(key):
        if f"i({key})" in plots[0]:
            key = f"i({key})"
        if key not in plots[0]:
            raise ValueError((key, list(plots[0])))
        return np.stack([p[key] for p in plots]).reshape(n, n, n)

    s, g, d = np.ogrid[:n, :n, :n]
    for node, ix in zip("sgd", (s, g, d)):
        if not np.allclose(read(f"v({node})"), sign * grid[ix], atol=1e-9, rtol=0):
            raise ValueError(f"invalid voltage sweep on {node}")
    current, gds, qg, qd, qs, *caps = [read(f"@{name}[{k}]") for k in fields]
    conductance = np.divide(
        abs(current), abs(d - s) * step, out=gds.copy(), where=d != s
    )
    if gf:
        qd, qs = np.where(d < s, qs, qd), np.where(d < s, qd, qs)
        cgd, cgs, cbd, cbs = caps

        def overlap(c):
            values = np.r_[c[0, 0, :0:-1], c[0, :, 0]]
            charge = integral(values, step)
            return charge - charge[n - 1]

        gd = overlap(cgd)[g - d + n - 1]
        gs = overlap(cgs.transpose(2, 1, 0))[g - s + n - 1]
        qg += gd + gs
        qd += integral(cbd[0, 0, :], step)[d] - gd
        qs += integral(cbs[:, 0, 0], step)[s] - gs
    else:
        qg, qd, qs = sign * qg, sign * qd, sign * qs
    if not (conductance.max() > 1e-6 and all(np.ptp(q) > 1e-19 for q in (qg, qd, qs))):
        raise ValueError(f"missing current or charge for {model}")
    return np.stack((np.log(np.maximum(1e-18, conductance)), qg, qd, qs), axis=-1)


def tables(spice, models, intervals):
    if not 12 <= intervals <= 80:
        raise ValueError("expected 12..80 intervals")
    step = (2.0 if spice.process == "gf180" else 0.8) / intervals
    margin = max(3, round(0.12 * intervals))
    n = intervals + 2 * margin + 1
    start = -margin * step
    salt = (
        spice.key
        + digest(Path(__file__))
        + digest(Path(__file__).with_name("spice.py"))
    )
    results = []
    for model in models:
        key = hashlib.sha256(f"{salt}:{intervals}:{model}".encode()).hexdigest()
        path = spice.cache / (key + ".npy")
        if not path.exists():
            data = sweep(spice, model, n, step, start)
            with tempfile.NamedTemporaryFile(dir=spice.cache, delete=False) as f:
                np.save(f, data, allow_pickle=False)
            Path(f.name).replace(path)
        data = np.load(path, allow_pickle=False)
        if (
            data.shape != (n, n, n, 4)
            or data.dtype != np.float64
            or not np.isfinite(data).all()
        ):
            raise ValueError(f"invalid cached table {path}")
        results.append(data)
    return start, step, np.stack(results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Extract TT BSIM tables at 27 C")
    parser.add_argument("workspace", type=Path)
    parser.add_argument("process", choices=["gf180", "asap7"])
    parser.add_argument("--intervals", type=int, default=32)
    args = parser.parse_args()
    spice = Spice(args.workspace, args.process)
    devices = [("n", 0.5), ("p", 1.0)]
    if args.process == "gf180":
        devices.append(("n", 0.28))
    clock = time.perf_counter()
    _, _, values = tables(
        spice, [geometry(*d, args.process) for d in devices], args.intervals
    )
    print(args.process, values.shape, f"{time.perf_counter() - clock:.6f} s")
