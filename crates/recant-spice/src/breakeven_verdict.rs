//! The conclusions of the break-even report (issue #130): the comparison
//! with CMOS at the lowest swept supply for the same cycle time (selected by
//! the lowest total at any supply), the points that beat CMOS at the same
//! supply (with any tank and with an on-chip tank only), the inductor
//! budget of break-even, the buffer on the best point's generator, the
//! gates' overshoot, and the limits of the runs.

use std::fmt::Write as _;

use crate::breakeven::{
    Best, Drive, ON_CHIP_L, Point, QS, RAMPS, REAL, VDDS, best_real, cmos_floor, lowest_total,
    margin, on_chip, q_needed,
};
use crate::breakeven_report::{aj, eta, ns};
use crate::breakeven_sweep::Results;
use crate::clockgen::Inductor;
use crate::clockgen_sweep::LOAD;
use crate::s2lal_bench::SWING_TOL;

fn describe(b: &Best) -> String {
    let (s, p, d, t, m) = *b;
    let tank = match (d, p.best_tank()) {
        (Drive::Resonant, Some(k)) => format!(
            ", tank {:.0} ps / {:.1} nH{} / {}+{} fins",
            k.half * 1e12,
            k.inductance() * 1e9,
            if k.inductance() > ON_CHIP_L {
                " (above the on-chip limit)"
            } else {
                ""
            },
            k.fins.0,
            k.fins.1
        ),
        _ => String::new(),
    };
    format!(
        "{} V, {} ns, Q {}, {}/{} fins (transfer/clamps), {} drive{tank}: η {}, total {} aJ against CMOS {} aJ \
at {} V (CMOS / total {m:.3})",
        s.vdd,
        ns(s.ramp),
        p.q,
        p.fins,
        p.clamps,
        d.name(),
        eta(p.eta(d)),
        aj(t),
        aj(s.cmos),
        s.vdd
    )
}

/// The inductor at `q` for `ramp`.
fn inductor(q: f64, ramp: f64) -> Inductor {
    Inductor {
        c_nom: LOAD,
        q,
        fins_t: 0,
        fins_c: 0,
        t_on: ramp,
    }
}

/// The verdict sections.
pub fn verdict(out: &mut String, r: &Results) {
    floor(out, r);
    driven(out, r);
    overshoot(out, r);
    limits(out);
    let _ = writeln!(out, "\n## Verdict\n");
    floor_lines(out, r);
    same_supply(out, r);
}

/// The comparison with CMOS at the lowest swept supply.
fn floor(out: &mut String, r: &Results) {
    let chip = on_chip(&r.points);
    let _ = writeln!(
        out,
        "\n## Against CMOS at the lowest swept supply\n\n\
The map compares each site with CMOS at the same supply. At a given cycle time (= ramp) CMOS is cheapest at the \
lowest swept supply ({} V); here it is set against the S2LAL point of the lowest total at that ramp at any \
supply and Q: with a real gate drive (chain or resonant), with a real drive whose tank is practical on chip \
(L ≤ {:.0} nH), and with ideal gate sources (the bound).\n\n\
| ramp (ns) | CMOS (aJ) | at (V) | lowest S2LAL total, real drive (aJ) | its point | S2LAL / CMOS | on-chip tank (aJ) | / CMOS | ideal drive (aJ) | / CMOS |\n|---|---|---|---|---|---|---|---|---|---|",
        VDDS[0],
        ON_CHIP_L * 1e9
    );
    for ramp in RAMPS {
        let Some(c) = cmos_floor(&r.sites, ramp) else {
            continue;
        };
        let sites = &r.sites;
        let at = move |p: &Point| sites[p.site].ramp == ramp;
        let real = lowest_total(sites, &r.points, &REAL, at);
        let chipped = lowest_total(sites, &chip, &REAL, at);
        let ideal = lowest_total(sites, &r.points, &[Drive::Ideal], at);
        let cell = |b: &Option<Best>| match b {
            Some(b) => (aj(b.3), format!("{:.2}", b.3 / c.cmos)),
            None => ("–".into(), "–".into()),
        };
        let point = real.map_or(
            "none run (the cell alone ≥ CMOS)".into(),
            |(s, p, d, ..)| {
                format!(
                    "{} V, Q {}, {}/{}, {}",
                    s.vdd,
                    p.q,
                    p.fins,
                    p.clamps,
                    d.name()
                )
            },
        );
        let ((rt, rr), (ct, cr), (it, ir)) = (cell(&real), cell(&chipped), cell(&ideal));
        let _ = writeln!(
            out,
            "| {} | {} | {} | {rt} | {point} | {rr} | {ct} | {cr} | {it} | {ir} |",
            ns(ramp),
            aj(c.cmos),
            c.vdd
        );
    }
}

/// The verdict lines of the comparison with CMOS at the lowest swept supply.
fn floor_lines(out: &mut String, r: &Results) {
    let sites = &r.sites;
    let ratio = |drives: &'static [Drive]| {
        RAMPS
            .iter()
            .filter_map(|&ramp| {
                let c = cmos_floor(sites, ramp)?;
                let b = lowest_total(sites, &r.points, drives, move |p| {
                    sites[p.site].ramp == ramp
                })?;
                Some((b.3 / c.cmos, b))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    };
    if let Some((x, b)) = ratio(&REAL) {
        let _ = writeln!(
            out,
            "- **Against CMOS at the lowest swept supply ({} V) at the same cycle time: {}.** The closest S2LAL point \
with a real gate drive costs {x:.2}× that CMOS: {}.",
            VDDS[0],
            if x < 1.0 {
                "a point breaks even"
            } else {
                "no point breaks even"
            },
            describe(&b)
        );
    }
    if let Some((x, b)) = ratio(&[Drive::Ideal]) {
        let _ = writeln!(
            out,
            "- With ideal gate sources (the bound for any recovered drive) the closest point costs {x:.2}× that CMOS{}: {}.",
            if x < 1.0 {
                " (it beats it: only a gate drive near ideal could)"
            } else {
                ""
            },
            describe(&b)
        );
    }
    let _ = writeln!(
        out,
        "- The lowest swept supply is the edge of the grid. CMOS keeps working below it (about 0.3–0.4 V at cycles of \
20–30 ns is an estimate, not run), which would lower the CMOS baseline and strengthen this result; S2LAL below \
{} V, and other flavors (SLVT), were not tried.",
        VDDS[0]
    );
}

/// The verdict lines of the comparison with CMOS at the same supply.
fn same_supply(out: &mut String, r: &Results) {
    let (sites, pts) = (&r.sites, &r.points);
    let chip = on_chip(pts);
    for q in QS {
        let wins: Vec<f64> = VDDS
            .into_iter()
            .filter(|&v| {
                best_real(sites, pts, move |p| p.q == q && sites[p.site].vdd == v)
                    .is_some_and(|b| b.4 > 1.0)
            })
            .collect();
        let any = best_real(sites, pts, move |p| p.q == q);
        let onc = best_real(sites, &chip, move |p| p.q == q);
        let _ = writeln!(
            out,
            "- Against CMOS at the same supply, Q {q}: a point beats it at {}. Best: {}.\n  - With the tank on chip only \
(L ≤ {:.0} nH): {}.",
            if wins.is_empty() {
                "no supply".to_string()
            } else {
                format!("{wins:?} V only")
            },
            any.map_or("none".into(), |b| describe(&b)),
            ON_CHIP_L * 1e9,
            onc.map_or("none".into(), |b| describe(&b))
        );
        if let Some(b) = any {
            budget(out, r, b);
            miller(out, b);
        }
    }
    let failed = pts
        .iter()
        .flat_map(|p| &p.tanks)
        .filter(|t| !t.calibrated())
        .count();
    let _ = writeln!(
        out,
        "- {failed} tank run(s) did not calibrate (on time over {} half periods; marked * in the resonant table) and are not used.",
        crate::breakeven::TANK_CAL_LIMIT
    );
}

/// The Q of break-even at the point `b` (from its twin at the other Q) and
/// the series resistance it leaves for the package at each swept Q.
fn budget(out: &mut String, r: &Results, b: Best) {
    let (s, p, d, t, _) = b;
    let other = r
        .points
        .iter()
        .find(|o| o.site == p.site && o.fins == p.fins && o.clamps == p.clamps && o.q != p.q);
    let Some((o, lo)) = other.and_then(|o| Some((o, s.total(o.loss(d)?)))) else {
        return;
    };
    let (qa, ta, qb, tb) = (p.q, t, o.q, lo);
    // total = a + b/Q; R_L = k/Q, so each ohm adds b/k
    let ((qh, th), (ql, tl)) = if qa > qb {
        ((qa, ta), (qb, tb))
    } else {
        ((qb, tb), (qa, ta))
    };
    let bq = (tl - th) / (1.0 / ql - 1.0 / qh);
    let k = inductor(1.0, s.ramp).r(s.ramp);
    let per_ohm = bq / k;
    let line = match q_needed((qh, th), (ql, tl), s.cmos) {
        Some(qn) => {
            let room = |q: f64| {
                let x = inductor(qn, s.ramp).r(s.ramp) - inductor(q, s.ramp).r(s.ramp);
                if x > 0.0 {
                    format!("{x:.2} Ω at Q {q}")
                } else {
                    format!("none at Q {q}")
                }
            };
            format!(
                "Q {qn:.0} ({:.1} nH at {:.0} MHz). Extra series resistance (package, bond wires, pads, board; not in these \
runs) allowed: {}, {}; each ohm adds {} aJ per buffer, against this point's margin of {} aJ",
                inductor(qn, s.ramp).l(s.ramp) * 1e9,
                0.5 / s.ramp * 1e-6,
                room(qh),
                room(ql),
                aj(per_ohm),
                aj(s.cmos - t)
            )
        }
        None => "none".into(),
    };
    let _ = writeln!(
        out,
        "  - Q of break-even there ({} drive; total = a + b/Q through Q {ql} and Q {qh}): {line}.",
        d.name()
    );
}

/// The effect of doubling the chains' energy (they are measured without
/// Miller charge) at the point `b`.
fn miller(out: &mut String, b: Best) {
    let (s, p, d, ..) = b;
    let extra = match (d, p.best_tank()) {
        (Drive::Resonant, Some(t)) => t.chains.0 + t.chains.1,
        _ => p.gate_real,
    };
    let Some(loss) = p.loss(d) else { return };
    let tot = s.total(loss + extra);
    let _ = writeln!(
        out,
        "  - With the chains' energy doubled (they are measured without Miller charge): CMOS / total {:.3}.",
        margin(s.cmos, tot)
    );
}

/// The gates' overshoot with the tank at the points the verdict names.
fn overshoot(out: &mut String, r: &Results) {
    if r.overshoots.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "\n## Gate overshoot with the tank\n\n\
The largest excursion of the transfer gate's NMOS and PMOS gates beyond the rails (above Vdd or below 0) over the \
measured window, rerun at the points the verdict names.\n\n\
| Vdd (V) | ramp (ns) | Q | T / clamp fins | tank half (ps) | overshoot (mV) | % of Vdd |\n|---|---|---|---|---|---|---|"
    );
    for o in &r.overshoots {
        let p = &r.points[o.point];
        let s = &r.sites[p.site];
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} / {} | {:.0} | {:.0} | {:.0}% |",
            s.vdd,
            ns(s.ramp),
            p.q,
            p.fins,
            p.clamps,
            o.half * 1e12,
            o.volts * 1e3,
            o.volts / s.vdd * 100.0
        );
    }
}

fn driven(out: &mut String, r: &Results) {
    let Some(dr) = &r.driven else { return };
    let p = &r.points[dr.point];
    let s = &r.sites[p.site];
    let e = dr.outcome.per_op();
    let res = p.loss(Drive::Resonant);
    let tot = res.map(|l| e + l / s.buffers());
    let _ = writeln!(
        out,
        "\n## The buffer on the best point's generator\n\n\
The best point's generator ({} V, {} ns, Q {}, {}/{} fins) drives the buffer and {:.0} replicas (the #105 bench); \
its gate sources are PWL, so its rails stand for the resonant drive's (same inductor, switches and calibration rule). \
E cell on these rails: {} aJ against {} aJ with ideal clocks ({:+.1}%); worst output deviation {:.2}% of Vdd \
(limit {:.0}%); rails' hold deviation {:.1} mV, input RMS {:.1} mV. With this E cell and the resonant drive's loss, \
the total is {} aJ against CMOS {} aJ (CMOS / total {}).",
        s.vdd,
        ns(s.ramp),
        p.q,
        p.fins,
        p.clamps,
        s.buffers() - 1.0,
        aj(e),
        aj(s.e()),
        (e / s.e() - 1.0) * 100.0,
        dr.outcome.swing_error * 100.0,
        SWING_TOL * 100.0,
        dr.run.hold_dev * 1e3,
        dr.run.input_rms * 1e3,
        tot.map_or("–".into(), aj),
        aj(s.cmos),
        tot.map_or("–".into(), |t| format!("{:.3}", s.cmos / t))
    );
}

/// The limits of these runs.
fn limits(out: &mut String) {
    let _ = writeln!(
        out,
        "\n## Limits of these runs\n\n\
- One flavor and corner: LVT, TT, 25 °C; the bare ASAP7 devices without extracted source/drain wiring; no wiring, \
package, bond-wire or board parasitics; the inductors are ideal apart from their series R (no self-resonance, no \
area): a tank spiral of tens of nH at 5 GHz is large and close to its self-resonance.\n\
- Timing is ideal: every transfer time is calibrated in a probe run to the inductor current's zero (a real \
controller must track it); the tank's probe keeps its isolated on time. The sensitivity to timing errors is not \
measured.\n\
- The cell's energy at every site is with ideal linear trapezoid clocks; only the best point's buffer is run on a \
generator's rails (with PWL gate drive). The flatness columns are shown, not used to select points.\n\
- The generator's clamps are on chains; only the transfer gate has the resonant drive. The chains are measured \
with the switch's drain and source fixed (no Miller charge); the verdict shows the effect of doubling them.\n\
- The tank's gates overshoot the rails on their swings (table above); a real design must clamp or tolerate it.\n\
- The grid is coarse: the ramps where a point breaks even lie between the swept ramps around them; clamp and tank \
sizes stop at the smallest swept (smaller trades flatness for energy); the lowest supply swept is {} V.\n\
- The tank inductor's Q and the generator inductor's Q are assumptions (realism section), not results.",
        VDDS[0]
    );
}
