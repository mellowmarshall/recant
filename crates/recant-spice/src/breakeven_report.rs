//! The markdown report of the break-even map (issue #130,
//! [`crate::breakeven_sweep`]).

use std::fmt::Write as _;

use crate::breakeven::{
    CLAMPS, Drive, FORCED_RESONANT, ON_CHIP_L, Point, QS, RAMPS, RESONANT_SLACK, TRANSFER_FINS,
    VDDS, margin, total,
};
use crate::breakeven_gate::{CAP_EDGE, TANK_HALVES, TANK_Q, TANK_SIZES};
use crate::breakeven_sweep::Results;
use crate::clockgen_results::gate_real;
use crate::clockgen_sweep::LOAD;
use crate::clocks::Timing;
use crate::s2lal_bench::SWING_TOL;

/// Energy in aJ, two decimals.
pub fn aj(x: f64) -> String {
    format!("{:.2}", x * 1e18)
}

fn pj(x: f64) -> String {
    if x.is_nan() {
        "–".into()
    } else {
        format!("{:.3}", x * 1e12)
    }
}

/// Time in ns.
pub fn ns(x: f64) -> String {
    format!("{}", x * 1e9)
}

/// An efficiency, or "–".
pub fn eta(x: Option<f64>) -> String {
    x.map_or("–".into(), |e| format!("{e:.4}"))
}

/// The drives in the order the report lists them.
const DRIVES: [Drive; 3] = [Drive::Ideal, Drive::Chain, Drive::Resonant];

/// The best point of site `k` at `q` with drive `d`.
fn best_at(r: &Results, k: usize, q: f64, d: Drive) -> Option<&Point> {
    crate::breakeven::best(&r.points, d, |p| p.site == k && p.q == q)
}

/// The report.
pub fn render(r: &Results) -> String {
    let mut out = String::new();
    head(&mut out, r);
    sites(&mut out, r);
    map(&mut out, r);
    points(&mut out, r);
    tanks(&mut out, r);
    realism(&mut out);
    crate::breakeven_verdict::verdict(&mut out, r);
    out
}

fn head(out: &mut String, r: &Results) {
    let edges: Vec<String> = r
        .edges
        .iter()
        .map(|(v, e)| format!("{v} V: {:.1} ps", e * 1e12))
        .collect();
    let _ = writeln!(
        out,
        "# Power clock slice 2: break-even map (#130)\n\n\
Bench: the #88 S2LAL buffer, LVT, TT, 25 °C, buffer load, ideal trapezoid clocks (cycle = 10 ramps). \
CMOS: the inverter FO1 of the same devices, α = ¼, same cycle time, its leakage over the cycle included (#88). \
Generator: the #105 flying inductor, one per complementary pair, on {} pF per rail (the clock capacitance \
of LOAD / c_cell buffers at each site), inductor sized for a half period of one ramp, \
transfer gates {TRANSFER_FINS:?} fins (swept at Q {} with clamps of {} fins; the other Q and clamps of {:?} fins at the best of them by ideal and by chain drive), transfer time calibrated to the \
inductor current's zero at every point. η = 1 − loss / circulated; the buffer's total per operation is \
E + loss / buffers; it beats CMOS when the total is lower (margin = CMOS / total > 1), i.e. when \
η > η_needed = 1 − (CMOS − E) / D.\n\n\
Gate drives: **ideal** = PWL sources (their small net; the bound for any drive that recovers the gate charge); \
**chain** = the #105 tapered inverter chains (fan-out 4) per gate; **resonant** = a simulated gate-drive tank: a \
second flying-inductor cell whose rails are the transfer gate's NMOS and PMOS gates, half periods {:?} ps (each run; \
the better is used), Q {TANK_Q}, sized for the gate capacitance (measured with an ideal {:.0} ps ramp, source and drain at \
Vdd/2), its own transfer gate and clamps (fins) one of {TANK_SIZES:?} (the lowest loss alone is used) on chains, \
its own supply metered; calibrated alone, then its on time and the generator's recalibrated together (the tank's \
current zero, and the clock current's zero less the measured delay to the slower gate's mid-swing); the generator's \
clamps close once the gates have swung. Its loss = its supply's net + \
its own chains. The resonant drive is run where the ideal-drive η is within {RESONANT_SLACK} of η_needed and at \
{} V, {} ns, {} fins for every Q. Gate edges of every PWL source: the slowest chain edge at the supply ({}).",
        LOAD * 1e12,
        QS[0],
        CLAMPS[0],
        &CLAMPS[1..],
        TANK_HALVES.map(|h| h * 1e12),
        CAP_EDGE * 1e12,
        FORCED_RESONANT.0,
        ns(FORCED_RESONANT.1),
        FORCED_RESONANT.2,
        edges.join(", ")
    );
}

fn sites(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Sites: the cell and CMOS\n\n\
\"–\": the cell alone costs at least CMOS (no generator can break even; none is run). \
Swing: the worst output deviation at the sample times (the #88 functional limit is {:.0}%).\n\n\
| Vdd (V) | ramp (ns) | cycle (ns) | E cell (aJ) | swing (% Vdd) | D (aJ) | CMOS (aJ) | η_needed | buffers |\n|---|---|---|---|---|---|---|---|---|",
        SWING_TOL * 100.0
    );
    for s in &r.sites {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {:.2} | {} | {} | {} | {:.0} |",
            s.vdd,
            ns(s.ramp),
            ns(Timing::new(s.vdd, s.ramp).cycle()),
            aj(s.e()),
            s.cell.swing_error * 100.0,
            aj(s.d()),
            aj(s.cmos),
            eta(s.eta_needed()),
            s.buffers()
        );
    }
}

fn map(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Break-even map\n\n\
Per site, Q and drive: the best point's margin CMOS / (E + loss per buffer) and its transfer / clamp fins; \
**bold** = beats CMOS (margin > 1). \"never\": the cell alone costs at least CMOS; \"–\": not run."
    );
    for vdd in VDDS {
        let mut head = "| ramp (ns) | η_needed |".to_string();
        let mut rule = "|---|---|".to_string();
        for q in QS {
            for d in DRIVES {
                head += &format!(" Q {q} {} |", d.name());
                rule += "---|";
            }
        }
        let _ = writeln!(out, "\n### {vdd} V\n\n{head}\n{rule}");
        for ramp in RAMPS {
            let Some(k) = r.sites.iter().position(|s| s.vdd == vdd && s.ramp == ramp) else {
                continue;
            };
            let s = &r.sites[k];
            let mut row = format!("| {} | {} |", ns(ramp), eta(s.eta_needed()));
            for q in QS {
                for d in DRIVES {
                    let cell = if s.eta_needed().is_none() {
                        "never".to_string()
                    } else {
                        match best_at(r, k, q, d).and_then(|p| total(s, p, d).map(|x| (p, x))) {
                            Some((p, (_, m))) if m > 1.0 => {
                                format!("**{m:.3}** ({}/{})", p.fins, p.clamps)
                            }
                            Some((p, (_, m))) => format!("{m:.3} ({}/{})", p.fins, p.clamps),
                            None => "–".into(),
                        }
                    };
                    row += &format!(" {cell} |");
                }
            }
            let _ = writeln!(out, "{row}");
        }
    }
}

fn points(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Generator points (PWL gate sources)\n\n\
R_L / T-gate: dissipated in the inductor's series resistance and in the transfer gate's channel (the rest is the \
clamps' refill and leakage). Chain T-gate: the chains' energy for the transfer gate's two gates (the clamps' \
chains are the rest of the chain drive).\n\n\
| Vdd (V) | ramp (ns) | Q | T / clamp fins | t_on (ns) | residual / hold dev. / input RMS (mV) | circulated (pJ) | R_L / T-gate (pJ) | chain T-gate / all (pJ) | η ideal | η chain | η resonant | total chain (aJ) | CMOS (aJ) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for p in &r.points {
        let s = &r.sites[p.site];
        let cycle = Timing::new(s.vdd, s.ramp).cycle();
        let ch: Vec<_> = r
            .chains
            .iter()
            .filter(|c| c.0 == s.vdd)
            .map(|c| (c.1, c.2, c.3))
            .collect();
        let tg =
            gate_real(&p.run.pulses[..2.min(p.run.pulses.len())], &ch, cycle).unwrap_or(f64::NAN);
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} / {} | {:.3} | {:.1} / {:.1} / {:.1} | {} | {} / {} | {} / {} | {} | {} | {} | {} | {} |",
            s.vdd,
            ns(s.ramp),
            p.q,
            p.fins,
            p.clamps,
            p.t_on * 1e9,
            p.run.residual * 1e3,
            p.run.hold_dev * 1e3,
            p.run.input_rms * 1e3,
            pj(p.run.circulated),
            pj(p.run.r_loss),
            pj(p.run.switch_loss),
            pj(tg),
            pj(p.gate_real),
            eta(p.eta(Drive::Ideal)),
            eta(p.eta(Drive::Chain)),
            eta(p.eta(Drive::Resonant)),
            aj(s.total(p.run.loss(p.gate_real))),
            aj(s.cmos)
        );
    }
}

fn tanks(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Resonant gate drive\n\n\
C gate: per gate. Gate edge: the NMOS gate's mean 10–90% swing in the generator. Tank loss: its supply's net + its \
own chains, in the generator (alone: on the transfer gate with source and drain at Vdd/2). Chain T-gate: what the \
chains of the transfer gate's two gates cost at the same point (from the PWL run). Saved (tank only) = 1 − tank loss / \
chain T-gate; it leaves out the generator's own extra loss with the slower gate edges, which η resonant includes. \
*: the tank's calibration failed (no current zero in its window; not used). L tank: its inductance (L = 2 T² / (π² C gate)). Hold dev. / input RMS: the clock rails' flatness in the generator with \
the tank (as in #105).\n\n\
| Vdd (V) | ramp (ns) | Q | T / clamp fins | C gate (fF) | tank half (ps) | L tank (nH) | tank fins | tank t_on (ps) | gate edge (ps) | tank R_L (pJ) | tank loss / alone (pJ) | chain T-gate (pJ) | saved (tank only) | hold dev. / input RMS (mV) | η resonant | η ideal | total (aJ) | CMOS / total |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for (p, t) in r
        .points
        .iter()
        .flat_map(|p| p.tanks.iter().map(move |t| (p, t)))
    {
        let s = &r.sites[p.site];
        let cycle = Timing::new(s.vdd, s.ramp).cycle();
        let ch: Vec<_> = r
            .chains
            .iter()
            .filter(|c| c.0 == s.vdd)
            .map(|c| (c.1, c.2, c.3))
            .collect();
        let tg =
            gate_real(&p.run.pulses[..2.min(p.run.pulses.len())], &ch, cycle).unwrap_or(f64::NAN);
        let tot = s.total(t.total_loss());
        let mark = if t.calibrated() { "" } else { "*" };
        let ton = format!("{:.0}{mark}", t.t_on * 1e12);
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} / {} | {:.1} | {:.0} | {:.1} | {} / {} | {} | {:.0} | {} | {} / {} | {} | {:.0}% | {:.1} / {:.1} | {} | {} | {} | {:.3} |",
            s.vdd,
            ns(s.ramp),
            p.q,
            p.fins,
            p.clamps,
            t.c_gate * 1e15,
            t.half * 1e12,
            t.inductance() * 1e9,
            t.fins.0,
            t.fins.1,
            ton,
            t.tank.edge * 1e12,
            pj(t.tank.r_loss),
            pj(t.loss()),
            pj(t.isolated_loss),
            pj(tg),
            (1.0 - t.loss() / tg) * 100.0,
            t.run.hold_dev * 1e3,
            t.run.input_rms * 1e3,
            eta(Some(t.eta())),
            eta(p.eta(Drive::Ideal)),
            aj(tot),
            margin(s.cmos, tot)
        );
    }
}

fn realism(out: &mut String) {
    let _ = writeln!(
        out,
        "\n## Inductor realism\n\n\
The generator's inductor for a half period of one ramp on {} pF per rail: L = 2 T² / (π² C), resonant \
frequency f = 1 / (2 T), series resistance R_L = π L / (T Q).\n\n\
| ramp (ns) | L (nH) | f (MHz) | R_L at Q {} (Ω) | R_L at Q {} (Ω) |\n|---|---|---|---|---|",
        LOAD * 1e12,
        QS[0],
        QS[1]
    );
    for ramp in RAMPS {
        let g = |q: f64| crate::clockgen::Inductor {
            c_nom: LOAD,
            q,
            fins_t: 0,
            fins_c: 0,
            t_on: ramp,
        };
        let _ = writeln!(
            out,
            "| {} | {:.1} | {:.0} | {:.3} | {:.3} |",
            ns(ramp),
            g(QS[0]).l(ramp) * 1e9,
            0.5 / ramp * 1e-6,
            g(QS[0]).r(ramp),
            g(QS[1]).r(ramp)
        );
    }
    let _ = writeln!(
        out,
        "\n(Estimates, not measured here.) An on-chip spiral in standard CMOS reaches Q of about 3–10, about 10–20 \
with a thick extra top metal (US patent 11581398, https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/11581398; \
an upper bound of about 15 from thin metal and substrate loss is also cited there), and the reported peaks of 20 are \
for nH coils at GHz in non-standard thick-copper processes (EPFL, https://infoscience.epfl.ch/record/148939). Q falls \
below its peak at lower frequency (Q = ωL/R with R near its DC value), so a 10–4000 nH spiral at 25–500 MHz is at \
the low end (Q 5–10 is optimistic), and inductances above a few tens of nH are not practical on chip at all. \
Q {} and {} therefore need package or board inductors: surface-mount air-core parts reach Q above 100 at \
100 MHz–1 GHz but only up to about 150 nH (Coilcraft air-core series, https://www.mouser.ca/smd-aircore-inductors), \
and µH ceramic wire-wound parts list minimum Q of 42–100 across the family (Coilcraft 1812CS, \
https://www.mouser.in/new/coilcraft/coilcraft-1812/), before the package's bond-wire, pad and trace resistance, \
which these runs leave out. One such inductor is needed per complementary pair per {} pF of clock load. \
The gate-drive tank's inductor (half periods {:?} ps, i.e. {:?} GHz; its inductance per row is in the resonant \
table) must be on chip, at Q {TANK_Q}; above about {:.0} nH (an estimate) a spiral at these frequencies is not practical.",
        QS[0],
        QS[1],
        LOAD * 1e12,
        TANK_HALVES.map(|h| h * 1e12),
        TANK_HALVES.map(|h| 0.5 / h * 1e-9),
        ON_CHIP_L * 1e9
    );
}
