//! Strict, ordered parser for the emitted deck dialect. The expected wire
//! names come from port order and wire identity in the verified graphs.

use super::{Timing, instance, models, probes, sources};
use crate::adiabatic::{AdiabaticCellCounts, AdiabaticNetlist};
use crate::balanced_signoff::BalancedPair;
use crate::physical_spec::Waveform;
use crate::spice_harness::SpiceHarnessConfig;
use std::str::Lines;

fn block(lines: &mut Lines<'_>, text: &str) -> Result<(), String> {
    for expected in text.lines() {
        if lines.next() != Some(expected) {
            return Err(format!("missing or invalid SPICE statement {expected}"));
        }
    }
    Ok(())
}

fn subcircuit(
    lines: &mut Lines<'_>,
    name: &str,
    phases: usize,
    net: &AdiabaticNetlist,
) -> Result<(), String> {
    for _ in 0..2 {
        if !lines.next().is_some_and(|line| line.starts_with("* ")) {
            return Err("missing subcircuit description".into());
        }
    }
    let mut ports = vec![".subckt".to_string(), name.into()];
    ports.extend((0..phases).map(|k| format!("phi{k}")));
    ports.extend(["vdd".into(), "vss".into()]);
    let mut nodes: Vec<_> = (0..net.wires.len()).map(|id| format!("w{id}")).collect();
    for (prefix, wires) in [("in", &net.inputs), ("out", &net.outputs)] {
        for (index, wire) in wires.iter().enumerate() {
            let node = format!("{prefix}_{index}");
            ports.extend([format!("{node}_t"), format!("{node}_f")]);
            if !nodes[wire.0].starts_with("in_") {
                nodes[wire.0] = node;
            }
        }
    }
    if !lines.next().is_some_and(|l| l.split_whitespace().eq(ports)) {
        return Err(format!("pin mismatch in {name}"));
    }
    for (i, w) in net.scratch_inputs.iter().enumerate() {
        let node = &nodes[w.0];
        block(
            lines,
            &format!("V_anc_{i}_t {node}_t vss 0\nV_anc_{i}_f {node}_f vdd 0"),
        )?;
    }
    for (i, (w, bit)) in net.const_wires.iter().enumerate() {
        let node = &nodes[w.0];
        let (t, f) = if *bit { ("vdd", "vss") } else { ("vss", "vdd") };
        block(
            lines,
            &format!("V_const_{i}_t {node}_t {t} 0\nV_const_{i}_f {node}_f {f} 0"),
        )?;
    }
    let mut counts = AdiabaticCellCounts::default();
    for stage in net.stages.iter().skip(1) {
        let s = stage.index;
        let phase = format!("phi{}", s % phases);
        block(lines, &format!("* stage {s} ({phase})"))?;
        for (i, cell) in stage.cells.iter().enumerate() {
            let mut fields = lines.next().ok_or("missing gate")?.split_whitespace();
            if fields.next() != Some(format!("X_s{s}_c{i}").as_str()) {
                return Err(format!("missing gate at {name} stage {s} index {i}"));
            }
            for pin in cell.inputs.iter().chain(&cell.outputs) {
                let node = &nodes[pin.0];
                for rail in ["t", "f"] {
                    if fields.next() != Some(format!("{node}_{rail}").as_str()) {
                        return Err(format!("dangling or misplaced {node}_{rail} at stage {s}"));
                    }
                }
            }
            if !fields.eq([&phase, "vdd", "vss", cell.kind.spice_cell_name(net.family)]) {
                return Err(format!("wrong phase, supply or model at {name} stage {s}"));
            }
            counts.record(cell.kind);
        }
    }
    if counts != net.metrics.cell_counts {
        return Err("unexpected gate or alignment buffer counts".into());
    }
    for (j, w) in net.outputs.iter().enumerate() {
        let node = &nodes[w.0];
        if node.starts_with("in_") {
            for rail in ["t", "f"] {
                block(
                    lines,
                    &format!("V_thru_{j}_{rail} {node}_{rail} out_{j}_{rail} 0"),
                )?;
            }
        }
    }
    block(lines, &format!(".ends {name}"))
}

fn supply(line: &str, timing: &Timing, tag: &str, k: usize) -> Result<(), String> {
    let source = line
        .strip_prefix(&format!("Vphi_{tag}_{k} phi_{tag}_{k} 0 "))
        .ok_or("invalid power-clock source")?;
    let vdd = timing.cfg.vdd_v;
    let n = timing.phases;
    if timing.waveform == Waveform::SinusoidalResonant {
        let body = source
            .strip_prefix("SIN(")
            .and_then(|s| s.strip_suffix(')'))
            .ok_or("expected a sinusoidal power clock")?;
        let angle = -90.0 - k as f64 * (360.0 / n as f64);
        let expected = [vdd / 2.0, vdd / 2.0, timing.cfg.freq_hz, 0.0, 0.0, angle];
        if !body
            .split_whitespace()
            .map(|s| s.parse::<f64>().ok())
            .eq(expected.map(Some))
        {
            return Err(format!(
                "invalid SIN amplitude, frequency or phase on {tag} phi{k}"
            ));
        }
        return Ok(());
    }
    let body = source
        .strip_prefix("PWL(")
        .and_then(|s| s.strip_suffix(") R=0"))
        .ok_or("expected a repeating trapezoid")?;
    let mut fields = body.split_whitespace();
    let mut previous = None;
    let rise = (k + 1) % n;
    let hold = (k + 2) % n;
    let fall = (k + 3) % n;
    let mut knots = [0, k, rise, hold, fall, n];
    knots.sort_unstable();
    for (index, &i) in knots.iter().enumerate() {
        if index > 0 && i == 0 {
            continue;
        }
        let mut number = || {
            fields
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or("missing or nonfinite PWL coordinate")
        };
        let (time, value) = (number()?, number()?);
        let voltage = if i % n == rise || i % n == hold {
            vdd
        } else {
            0.0
        };
        if previous.is_some_and(|t| t >= time) || time != i as f64 * timing.slot || value != voltage
        {
            return Err(format!("invalid PWL sequence or lag on {tag} phi{k}"));
        }
        previous = Some(time);
    }
    if fields.next().is_some() {
        return Err("extra PWL coordinates".into());
    }
    Ok(())
}

/// Check the complete harness, including ties, model definitions, both
/// subcircuits, isolated loads and all final-cycle probes. Each cell pin
/// must denote the exact graph wire, even when the wrong net also exists.
pub fn validate_balanced_spice(
    pair: &BalancedPair<'_>,
    cfg: SpiceHarnessConfig,
    text: &str,
) -> Result<(), String> {
    let timing = Timing::new(pair, cfg)?;
    let mut lines = text.lines();
    block(&mut lines, &models(pair, cfg.vdd_v))?;
    for (design, _, net) in pair.designs() {
        subcircuit(
            &mut lines,
            &format!("{}_{design}", pair.name),
            pair.phases,
            net,
        )?;
    }
    block(&mut lines, &sources(pair, cfg))?;
    for (design, tag, _) in pair.designs() {
        for k in 0..pair.phases {
            supply(lines.next().ok_or("missing supply")?, &timing, tag, k)?;
        }
        block(&mut lines, &instance(pair, design, tag))?;
    }
    let step = cfg.t_step_s;
    block(
        &mut lines,
        &format!(".TRAN {step:e} {:e} 0 {step:e}", timing.stop),
    )?;
    for (_, tag, _) in pair.designs() {
        block(&mut lines, &probes(pair.phases, tag, &timing))?;
    }
    if !lines.eq([".END"]) {
        return Err("incomplete deck or extra statements".into());
    }
    Ok(())
}
