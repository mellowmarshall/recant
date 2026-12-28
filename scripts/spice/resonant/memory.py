from dataclasses import replace

import numpy as np


def with_read_ports(cell):
    if cell.process != "gf180":
        raise ValueError("read ports require GF180")
    fets = cell.fets.copy()
    caps = cell.caps.copy()
    initial = {}
    for phase in range(4):
        names = [
            f"xm{phase}_{node}"
            for node in (
                "q",
                "qb",
                "m",
                "mb",
                "bit",
                "bitb",
                "sense",
                "senseb",
                "out",
                "outb",
            )
        ]
        q, qb, m, mb, bl, blb, sa, sab, out, outb = names
        word, bus, sample, recover = [f"s{(phase + k) % 4}" for k in range(4)]
        initial.update(
            {
                q: "vdd",
                qb: "0",
                m: bus,
                mb: "0",
                bl: bus,
                blb: "0",
                sa: sample,
                sab: "0",
                out: recover,
                outb: "0",
            }
        )

        def fet(d, g, s, kind, w):
            area, edge = w * 0.5, 2 * (w + 0.5)
            fets.append(
                (
                    d,
                    g,
                    s,
                    f"{kind}mos_3p3 w={w:g}u l=0.28u ad={area:g}p as={area:g}p "
                    f"pd={edge:g}u ps={edge:g}u",
                )
            )

        for stored, opposite, middle, line, other, sense in (
            (q, qb, m, bl, blb, sa),
            (qb, q, mb, blb, bl, sab),
        ):
            fet(stored, opposite, "vdd", "p", 0.22)
            fet(stored, opposite, "0", "n", 0.44)
            fet(middle, stored, bus, "n", 0.44)
            fet(line, word, middle, "n", 0.44)
            fet(line, other, bus, "p", 4.0)
            fet(line, other, "0", "n", 1.5)
            fet(line, sense, bus, "n", 2.5)
            caps.append((line, "0", 35e-15))
        for a, b, clk, pos, neg, rev in (
            (sa, sab, sample, bl, blb, (out, outb)),
            (out, outb, recover, sa, sab, ()),
        ):
            for j, (d, other, g) in enumerate(((a, b, pos), (b, a, neg))):
                fet(d, g, clk, "n", 0.33)
                fet(d, other, clk, "p", 0.66)
                fet(d, other, "0", "n", 0.33)
                if rev:
                    fet(d, rev[j], clk, "n", 0.33)
                caps.append((d, "0", 5e-15))
    return replace(
        cell, fets=fets, caps=caps, signals=cell.signals + list(initial), memory=initial
    )


def read_error_mv(cell, rails):
    error = 0
    for phase in range(4):

        def node(name):
            return rails[:, 8 + cell.signals.index(f"xm{phase}_{name}")]

        error = max(error, np.max(abs(node("q") - cell.vdd)), np.max(abs(node("qb"))))
        for offset, name in enumerate(("bit", "sense", "out"), 1):
            clk = rails[:, 4 + (phase + offset) % 4]
            high = clk > cell.vdd / 2
            starts = np.flatnonzero(high & ~np.roll(high, 1))
            if len(starts) != cell.orbit:
                raise ValueError("unexpected number of memory clock crossings")
            ends = np.r_[starts[1:], starts[0] + len(clk)]
            peaks = [
                (a + np.argmax(np.take(clk, range(a, b), mode="wrap"))) % len(clk)
                for a, b in zip(starts, ends)
            ]
            error = max(
                error,
                np.max(abs(node(name)[peaks] - cell.vdd)),
                np.max(abs(node(name + "b")[peaks])),
            )
    return float(error * 1000)
