import argparse
import struct
import zlib
import tempfile
import time
from pathlib import Path

import numpy as np

from spice import Spice


def integral(c, step):
    increments = 0.5 * step * (c[1:] + c[:-1])
    return np.r_[0.0, np.cumsum(increments)]


def sweep(spice, model, n, step, start):
    gf = spice.process == "gf180"
    name = "m1" if gf else "n1"
    sign = -1 if model.startswith("p") else 1
    fields = ["id" if gf else "ids", "gds", "qg", "qd", "qs"]
    if gf:
        fields.extend(["cgdo", "cgso", "capbd", "capbs", "ibd", "ibs"])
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
        cgd, cgs, cbd, cbs, ibd, ibs = caps
        junction = -np.stack((ibd[0, 0, :], ibs[:, 0, 0]), axis=-1)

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
        junction = np.zeros((n, 2))
        qg, qd, qs = sign * qg, sign * qd, sign * qs
    if not (conductance.max() > 1e-6 and all(np.ptp(q) > 1e-19 for q in (qg, qd, qs))):
        raise ValueError(f"missing current or charge for {model}")
    data = np.stack((np.log(np.maximum(1e-18, conductance)), qg, qd, qs), axis=-1)
    zero = round(-start / step)
    high = n - 1 - zero
    return data, junction, abs(current[zero, high, high])


def export(spice, models, intervals, extended, output):
    if not 12 <= intervals <= 80 or not models or len(models) > 128:
        raise ValueError("expected 12..80 intervals and 1..128 models")
    gf = spice.process == "gf180"
    if extended and not gf:
        raise ValueError("extended junction range requires GF180")
    step = (2.0 if gf else 0.8) / intervals
    floor = (0.45 if extended else 0.25) if gf else 0.08
    margin = int(np.ceil(floor / step)) + 1
    n = intervals + 2 * margin + 1
    start = -margin * step
    with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as f:
        try:
            checksum = 0

            def emit(data):
                nonlocal checksum
                checksum = zlib.crc32(data, checksum)
                f.write(data)

            emit(
                struct.pack(
                    "<8sIIddd",
                    f"RPSS{spice.corner}03".encode("ascii"),
                    n,
                    len(models),
                    start,
                    step,
                    floor,
                )
            )
            for model in models:
                data, junction, dc = sweep(spice, model, n, step, start)
                emit(struct.pack("<I", len(model)))
                emit(model.encode("ascii"))
                emit(struct.pack("<d", dc))
                for block in (data, junction):
                    if not np.isfinite(block).all():
                        raise ValueError("nonfinite BSIM data")
                    emit(block.astype("<f8", copy=False).tobytes())
            f.write(struct.pack("<I", checksum))
            f.flush()
            Path(f.name).replace(output)
        finally:
            Path(f.name).unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Extract BSIM tables at a fixed PVT corner"
    )
    parser.add_argument("workspace", type=Path)
    parser.add_argument("process", choices=["gf180", "asap7"])
    parser.add_argument("models", type=Path, help="device geometries from recant-pss")
    parser.add_argument("output", type=Path)
    parser.add_argument("--corner", choices=["TT", "SS", "FF"], default="TT")
    parser.add_argument("--intervals", type=int, default=48)
    parser.add_argument(
        "--extended", action="store_true", help="cover -450 mV on internal nodes"
    )
    args = parser.parse_args()
    clock = time.perf_counter()
    export(
        Spice(args.workspace, args.process, args.corner),
        args.models.read_text().splitlines(),
        args.intervals,
        args.extended,
        args.output,
    )
    print(args.process, args.output, f"{time.perf_counter() - clock:.6f} s")
