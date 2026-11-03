//! The markdown report of the power-clock experiments of issue #105
//! ([`crate::clockgen_sweep`]).

use std::fmt::Write as _;

use crate::clockgen::Generator;
use crate::clockgen_drive::CHAIN_FANOUT;
use crate::clockgen_results::{self, Driven, GenPoint, Kind, Results, SPEC_RISE, best, flat_spec};
use crate::clockgen_run::TEN_NINETY;
use crate::clockgen_sweep::{
    FLAVOR, LOAD, OFFSETS, RAMP, REAL_Q, STEP_CUT, STEPS, TANK_RATIO, VDD,
};
use crate::clockgen_wave::RIPPLE_PERIODS;
use crate::clocks::Timing;
use crate::s2lal_bench::SWING_TOL;
use crate::s2lal_report_clocks::{eta_break_even, eta_rise};

fn aj(x: f64) -> String {
    format!("{:.2}", x * 1e18)
}

fn pj(x: f64) -> String {
    format!("{:.3}", x * 1e12)
}

fn mv(x: f64) -> String {
    if x.is_nan() {
        "–".into()
    } else {
        format!("{:.1}", x * 1e3)
    }
}

fn ps(x: f64) -> String {
    if x.is_nan() {
        "–".into()
    } else {
        format!("{:.0}", x * 1e12)
    }
}

/// The buffer's ideal-clock energy per operation and the energy the
/// clocks deliver per operation.
fn e_d(r: &Results) -> (f64, f64) {
    r.baseline.as_ref().map_or((f64::NAN, f64::NAN), |o| {
        (o.per_op(), o.clocks().delivered / o.ops as f64)
    })
}

/// The buffer's energy per operation with a generator of real gate drive:
/// the ideal-clock energy plus the generator's loss per buffer.
fn total(r: &Results, p: &GenPoint) -> f64 {
    e_d(r).0 + p.per_buffer()
}

fn describe(g: &Generator) -> String {
    match g {
        Generator::Inductor(i) => format!(
            "flying inductor, Q {}, transfer {} fins, clamps {} fins",
            i.q, i.fins_t, i.fins_c
        ),
        Generator::Stepwise(s) => format!("stepwise N = {}, {} fins", s.steps, s.fins),
    }
}

fn head(out: &mut String, r: &Results) {
    let (e, d) = e_d(r);
    let _ = writeln!(
        out,
        "# Power clock slice 1: rail flatness, flying inductor and stepwise drivers (#105)\n\n\
Bench: the #88 S2LAL buffer, {}, TT, {VDD} V, ramp {} ps (cycle {:.0} ns), buffer load. \
Ideal clocks: E = {} aJ/op, the clocks deliver D = {} aJ/op. Conventional inverter FO1, α = ¼, same cycle: {} aJ. \
Clock capacitance of one buffer per rail of its pair (φ̂1/φ̌1): {:.3} fF (from the delivered energy, C = 2 D_phase / V²); \
one generator drives {} pF per rail = {} buffers. \
Efficiency η = 1 − loss / circulated (the #88 definition); a generator at η adds (1 − η)·D_pair per buffer. \
From #88: break-even with CMOS at η = {:.4}, the cell's own loss doubled at η = {:.4}.\n",
        FLAVOR.lib(),
        ps(RAMP),
        Timing::new(VDD, RAMP).cycle() * 1e9,
        aj(e),
        aj(d),
        aj(r.cmos),
        r.c_cell * 1e15,
        LOAD * 1e12,
        r.cells,
        eta_break_even(e, d, r.cmos),
        eta_rise(e, d, 1.0),
    );
}

fn exp1(out: &mut String, r: &Results) {
    let e0 = e_d(r).0;
    let _ = writeln!(
        out,
        "## 1. Rail flatness\n\nE/op (aJ) with one rail of the buffer's clock pair perturbed on its flats (ramps linear between the moved levels; the ripple has {RIPPLE_PERIODS} periods per flat). ΔV at +{:.0}% is interpolated.\n",
        SPEC_RISE * 100.0
    );
    let cols: Vec<String> = OFFSETS.iter().map(|d| format!("{} mV", d * 1e3)).collect();
    let _ = writeln!(
        out,
        "| perturbation | 0 mV | {} | ΔV at +{:.0}% (mV) |\n|---|---|{}---|",
        cols.join(" | "),
        SPEC_RISE * 100.0,
        "---|".repeat(cols.len())
    );
    for k in Kind::ALL {
        let pts: Vec<(f64, f64)> = r
            .flat
            .iter()
            .filter(|p| p.0 == k)
            .map(|p| (p.1, p.2.per_op()))
            .collect();
        let row: Vec<String> = pts.iter().map(|p| aj(p.1)).collect();
        let s = clockgen_results::spec(e0, &pts, SPEC_RISE).map_or("none (E falls)".into(), mv);
        let _ = writeln!(
            out,
            "| {} | {} | {} | {s} |",
            k.name(),
            aj(e0),
            row.join(" | ")
        );
    }
    let _ = writeln!(
        out,
        "\nWorst output deviation from its logic level at the sample times (% of Vdd; the #88 functional limit is {:.0}%):\n\n| perturbation | {} |\n|---|{}",
        SWING_TOL * 100.0,
        cols.join(" | "),
        "---|".repeat(cols.len())
    );
    for k in Kind::ALL {
        let row: Vec<String> = r
            .flat
            .iter()
            .filter(|p| p.0 == k)
            .map(|p| format!("{:.2}", 100.0 * p.2.swing_error))
            .collect();
        let _ = writeln!(out, "| {} | {} |", k.name(), row.join(" | "));
    }
    if let Some((dv, k)) = flat_spec(r) {
        let _ = writeln!(
            out,
            "\n**Spec:** a constant offset of the rails from their levels during the holds must stay within {} mV ({:.2}% of Vdd); set by: {}. A lower active level lowers the energy but also the output swing (table above).\n",
            mv(dv),
            100.0 * dv / VDD,
            k.name()
        );
    }
}

fn exp2(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "## 2. Ramp shape\n\nLinear against half-cosine ramps (the LC transition's shape), same ramp time, ideal flats, every clock and data rail shaped.\n\n\
| ramp (ps) | E linear (aJ) | E half-cosine (aJ) | ratio (π²/8 = {:.3} for an RC load) |\n|---|---|---|---|",
        std::f64::consts::PI.powi(2) / 8.0
    );
    for (ramp, lin, half) in &r.shape {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.3} |",
            ps(*ramp),
            aj(lin.per_op()),
            aj(half.per_op()),
            half.per_op() / lin.per_op()
        );
    }
}

fn chains(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## Gate drive\n\nTapered inverter chains (fan-out {CHAIN_FANOUT}, from 1 fin) driving one switch gate. Every generator gate source uses a linear 0–100% edge of {} ps (the slowest 10–90% chain edge / {TEN_NINETY}). Real drive energy = pulses × energy per pulse + leakage × cycle.\n\n\
| fins | device | energy per pulse (fJ) | leakage (nW) | 10–90% edge (ps) |\n|---|---|---|---|---|",
        ps(r.edge)
    );
    for (fins, pmos, c) in &r.chains {
        let _ = writeln!(
            out,
            "| {fins} | {} | {:.2} | {:.2} | {:.1} |",
            if *pmos { "PMOS" } else { "NMOS" },
            c.e_pulse * 1e15,
            c.p_leak * 1e9,
            c.edge * 1e12
        );
    }
}

fn gen_table(out: &mut String, r: &Results, pts: &[GenPoint], inductor: bool) {
    let cmos = r.cmos;
    let _ = writeln!(
        out,
        "| generator | load (pF) | buffers | timing | {}ramp 10–90 (ps) | residual (mV) | hold dev. (mV) | input RMS (mV) | circulated (pJ) | supply − tanks − loads (pJ) | {} | gate ideal / real (pJ) | η ideal | η real | +E per buffer (aJ) | E/op total (aJ) | CMOS / total | switch fins | {} |\n|{}",
        if inductor { "t_on (ps), " } else { "" },
        if inductor {
            "R_L / T-gate loss (pJ)"
        } else {
            "tank drift (pJ)"
        },
        if inductor { "L (nH)" } else { "tanks (pF)" },
        "---|".repeat(19)
    );
    for p in pts {
        let ru = &p.run;
        let (t_on, area, fins, split) = match p.generator {
            Generator::Inductor(i) => (
                format!("{}, ", ps(i.t_on)),
                format!("{:.2}", i.l(RAMP) * 1e9),
                2 * i.fins_t + 4 * i.fins_c,
                format!("{} / {}", pj(ru.r_loss), pj(ru.switch_loss)),
            ),
            Generator::Stepwise(s) => (
                String::new(),
                format!("{:.0}", (s.steps - 1) as f64 * s.tank * 1e12),
                2 * (2 + 2 * (s.steps as u32 - 1)) * s.fins,
                pj(ru.tanks),
            ),
        };
        let timing = match (p.generator, p.calibrated) {
            (Generator::Stepwise(_), _) => "fixed",
            (_, true) => "calibrated",
            (_, false) => "nominal's",
        };
        let tot = total(r, p);
        let _ = writeln!(
            out,
            "| {}{} | {:.0} | {:.0} | {timing} | {t_on}{} | {} | {} | {} | {} | {} | {split} | {} / {} | {:.4} | {:.4} | {} | {} | {:.2} | {fins} | {area} |",
            describe(&p.generator),
            if clockgen_results::drifting(ru) {
                " *"
            } else {
                ""
            },
            p.load * 1e12,
            p.buffers,
            ps(ru.ramp),
            mv(ru.residual),
            mv(ru.hold_dev),
            mv(ru.input_rms),
            pj(ru.circulated),
            pj(ru.supply - ru.tanks - ru.load_net),
            pj(ru.gate_ideal),
            pj(p.gate_real),
            p.eta_ideal(),
            p.eta_real(),
            aj(p.per_buffer()),
            aj(tot),
            cmos / tot,
        );
    }
}

fn exp34(out: &mut String, r: &Results) {
    let _ = writeln!(
        out,
        "\n## 3. Flying inductor\n\nOne pair on two linear loads, inductor sized for a half period = ramp at {} pF; the transfer time is calibrated to the inductor current's zero (\"calibrated\") or kept from the nominal load (\"nominal's\"). Residual: the rails' distance from their levels when the clamps turn on. Hold deviation: the largest distance during the holds (one tick after a swap until the next). Input RMS: the worse rail's RMS distance in the ticks in which the clocked cells' inputs move (for information: experiment 5 shows it does not predict the cell's energy). R_L / T-gate loss: dissipated in the inductor's resistance and in the transfer gate (the rest of the supply's net is the clamps' refill and leakage). A ±30% load is ±30% buffers on the generator. +E per buffer = loss with real gate drive / buffers; E/op total = ideal-clock E + that.\n",
        LOAD * 1e12
    );
    gen_table(out, r, &r.inductor, true);
    let cut: Vec<String> = STEP_CUT
        .iter()
        .map(|(n, f)| format!("N = {n} at {f} fins"))
        .collect();
    let _ = writeln!(
        out,
        "\n## 4. Stepwise (switched-capacitor) driver\n\nTanks of {TANK_RATIO}× the nominal load, shared by both rails; equal steps of ramp / N; the tanks run to their periodic state first (tank drift: the tanks' energy change per cycle left in the window, subtracted from the loss; \"*\" marks a row over the periodic-state tolerance). The ideal loss is C V² / N per rail per cycle against ½ C V² circulated, so η ≤ 1 − 2/N ({}). Cut: {} (see `STEP_CUT`).\n",
        STEPS
            .map(|n| format!("{:.2} for N = {n}", 1.0 - 2.0 / n as f64))
            .join(", "),
        cut.join(", ")
    );
    gen_table(out, r, &r.stepwise, false);
}

fn exp5(out: &mut String, r: &Results) {
    let e0 = e_d(r).0;
    let spec = flat_spec(r).map_or(f64::NAN, |s| s.0);
    let _ = writeln!(
        out,
        "\n## 5. The buffer on the generators\n\nThe best flying inductor at Q {REAL_Q}, the best one there whose input RMS on the linear load is under the spec (if another; a heuristic choice), and the best stepwise driver drive the buffer's pair; the load is the real buffer and {} replicas (a current-controlled source per rail), the other clocks and the data drivers are the generator's recorded waveform (and a stepwise driver's tanks start at their periodic voltages). E cell: the buffer's energy with this waveform (ideal clocks: {} aJ). Total = E cell + generator loss (real gate drive) per buffer. Within spec: the cell's energy rises by at most {:.0}% over the ideal clocks (the rule that set the {} mV spec of experiment 1, measured directly); input RMS and the peak hold deviation are shown but do not predict it (a decaying tail after a swap is not a constant offset). \"*\": tank drift over the periodic-state tolerance. η on the linear load: the same generator's row in experiments 3–4; for the flying inductor the two agree, for the stepwise driver the in-situ loss is lower than on the linear capacitor of the same delivered energy (not resolved; the cell's voltage-dependent clock capacitance with incompletely settled steps is the likely cause).\n\n\
| generator | E cell (aJ) | η ideal, linear load | η ideal | η real | gen. loss per buffer, ideal / real gate (aJ) | E/op total (aJ) | CMOS FO1 α=¼ (aJ) | CMOS / total | hold dev. (mV) | input RMS (mV) | within spec | reltol |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|",
        r.cells - 1.0,
        aj(e0),
        SPEC_RISE * 100.0,
        mv(spec)
    );
    for d in &r.driven {
        let Driven {
            point,
            outcome,
            run,
            reltol,
        } = d;
        let gr =
            clockgen_results::gate_real(&run.pulses, &r.chains, Timing::new(VDD, RAMP).cycle())
                .unwrap_or(f64::NAN);
        let n = point.buffers;
        let tot = outcome.per_op() + run.loss(gr) / n;
        let _ = writeln!(
            out,
            "| {}{} | {} | {:.4} | {:.4} | {:.4} | {} / {} | {} | {} | {:.2} | {} | {} | {} | {} |",
            describe(&point.generator),
            if clockgen_results::drifting(run) {
                " *"
            } else {
                ""
            },
            aj(outcome.per_op()),
            point.eta_ideal(),
            run.eta(run.gate_ideal),
            run.eta(gr),
            aj(run.loss(run.gate_ideal) / n),
            aj(run.loss(gr) / n),
            aj(tot),
            aj(r.cmos),
            r.cmos / tot,
            mv(run.hold_dev),
            mv(run.input_rms),
            if outcome.per_op() <= (1.0 + SPEC_RISE) * e0 {
                "yes"
            } else {
                "no"
            },
            reltol.map_or("1e-6 (header)".into(), |x| format!("{x:e}"))
        );
    }
}

fn summary(out: &mut String, r: &Results) {
    let (e, d) = e_d(r);
    let _ = writeln!(out, "## Summary\n");
    if let Some((dv, _)) = flat_spec(r) {
        let _ = writeln!(
            out,
            "- Flatness spec: {} mV ({:.2}% of Vdd) constant offset on the inactive levels during the holds (+{:.0}% energy).",
            mv(dv),
            100.0 * dv / VDD,
            SPEC_RISE * 100.0
        );
    }
    for (name, p) in [
        (
            format!("Best flying inductor at Q {REAL_Q}"),
            best(
                &r.inductor,
                LOAD,
                |p| matches!(p.generator, Generator::Inductor(i) if i.q == REAL_Q),
            ),
        ),
        (
            "Best flying inductor (any Q)".into(),
            best(&r.inductor, LOAD, |_| true),
        ),
        ("Best stepwise".into(), best(&r.stepwise, LOAD, |_| true)),
    ] {
        if let Some(p) = p {
            let _ = writeln!(
                out,
                "- {name}: {}: η = {:.3} real gate drive ({:.3} ideal); E/op with the generator {} aJ against CMOS {} aJ ({:.2}×).",
                describe(&p.generator),
                p.eta_real(),
                p.eta_ideal(),
                aj(total(r, p)),
                aj(r.cmos),
                total(r, p) / r.cmos
            );
        }
    }
    let ideal_max = r
        .inductor
        .iter()
        .chain(&r.stepwise)
        .filter(|p| p.load == LOAD)
        .map(GenPoint::eta_ideal)
        .fold(f64::NAN, f64::max);
    let _ = writeln!(
        out,
        "- Break-even with CMOS needs η ≥ {:.4}; the best measured with real gate drive is {:.4}, with ideal (fully recovered) gate drive {:.4}. Keeping the supply to +{:.0}% of the cell's own loss needs η ≥ {:.4}.\n",
        eta_break_even(e, d, r.cmos),
        r.inductor
            .iter()
            .chain(&r.stepwise)
            .filter(|p| p.load == LOAD)
            .map(GenPoint::eta_real)
            .fold(f64::NAN, f64::max),
        ideal_max,
        SPEC_RISE * 100.0,
        eta_rise(e, d, SPEC_RISE),
    );
}

fn limits(out: &mut String) {
    let _ = writeln!(
        out,
        "\n## Limits of these runs\n\n\
- One operating point: {}, TT, {VDD} V, ramp {} ps; the stepwise driver is not run at other frequencies and the flatness spec is not run at other supplies or flavors.\n\
- Resonant (recovered) gate drive is not simulated: \"gate ideal\" (ideal sources, which get the gate charge back) is its upper bound and \"real\" a CMOS chain per gate.\n\
- No wiring, package or tank parasitics; the inductor is ideal apart from its series R; switches are bare ASAP7 devices without extracted source/drain wiring.\n\
- Timing is ideal: the transfer gate turns off at the inductor current's zero, found in a probe run (\"calibrated\"); a real controller must track it.\n\
- The gate-driver chain is measured with the switch's drain and source fixed (no Miller charge) and its leakage in one input state; the real gate drive leaves out the ideal sources' small net.\n\
- In experiment 5 the N buffers switch together with the same data (the worst case for the rails); the cell's energy there also includes the half-cosine shape (experiment 2) and the slower approach to the active level, which lowers it.",
        FLAVOR.lib(),
        ps(RAMP)
    );
}

/// The report.
pub fn render(r: &Results) -> String {
    let mut out = String::new();
    head(&mut out, r);
    summary(&mut out, r);
    exp1(&mut out, r);
    exp2(&mut out, r);
    chains(&mut out, r);
    exp34(&mut out, r);
    exp5(&mut out, r);
    limits(&mut out);
    out
}
