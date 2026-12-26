//! Recognize the emitted dialect only. Check pins in graph order so that
//! duplicate, reordered or unconsumed declarations cannot mask a missing one.

use super::{DRIVER, DifferentialBench, FINISH, bench_header, library};
use crate::adiabatic::{AdiabaticCellCounts, AdiabaticNetlist};
use std::str::Lines;

fn expect(lines: &mut Lines<'_>, wanted: &str) -> Result<(), String> {
    if lines.next() != Some(wanted) {
        return Err(format!("expected Verilog line {wanted}"));
    }
    Ok(())
}

fn check_design(
    lines: &mut Lines<'_>,
    name: &str,
    net: &AdiabaticNetlist,
    phases: usize,
) -> Result<(), String> {
    let pins = lines
        .next()
        .and_then(|l| l.strip_prefix(&format!("module {name}(")))
        .and_then(|l| l.strip_suffix(");"))
        .ok_or("invalid module declaration")?;
    let mut ports = pins.split(", ");
    for k in 0..phases {
        if ports.next() != Some(format!("input phi{k}").as_str()) {
            return Err(format!("missing or misplaced clock phi{k}"));
        }
    }
    let input = format!("input [{}:0] din", net.inputs.len() - 1);
    let output = format!("output [{}:0] dout", net.outputs.len() - 1);
    if !ports.eq([input, output]) {
        return Err("inconsistent data ports".into());
    }
    for (bit, w) in net.inputs.iter().enumerate() {
        expect(lines, &format!("  wire w{} = din[{bit}];", w.0))?;
    }
    for w in &net.scratch_inputs {
        expect(lines, &format!("  wire w{} = 1'b0;", w.0))?;
    }
    for (w, bit) in &net.const_wires {
        expect(lines, &format!("  wire w{} = 1'b{};", w.0, u8::from(*bit)))?;
    }
    let mut counts = AdiabaticCellCounts::default();
    for stage in &net.stages {
        for (id, cell) in stage.cells.iter().enumerate() {
            for w in &cell.outputs {
                expect(lines, &format!("  reg w{};", w.0))?;
            }
            let (model, args) = lines
                .next()
                .and_then(|l| l.strip_prefix("  `rc_"))
                .and_then(|l| l.strip_suffix(')'))
                .and_then(|l| l.split_once('('))
                .ok_or("missing clocked cell")?;
            let mut args = args.split(',');
            if model != cell.kind.spice_cell_name(net.family)
                || args.next() != Some(format!("s{}_c{id}", cell.stage).as_str())
                || args.next() != Some(format!("phi{}", cell.stage % phases).as_str())
            {
                return Err(format!(
                    "cell type or clock mismatch at stage {}",
                    stage.index
                ));
            }
            for pin in cell.inputs.iter().chain(&cell.outputs) {
                let wire = args.next().and_then(|a| a.strip_prefix('w'));
                if wire != Some(pin.0.to_string().as_str()) {
                    return Err(format!(
                        "miswired cell at stage {} pin {}",
                        stage.index, pin.0
                    ));
                }
            }
            if args.next().is_some() {
                return Err("extra cell pin".into());
            }
            counts.record(cell.kind);
        }
    }
    if counts != net.metrics.cell_counts {
        return Err("cell or alignment buffer count mismatch".into());
    }
    for (bit, w) in net.outputs.iter().enumerate() {
        expect(lines, &format!("  assign dout[{bit}] = w{};", w.0))?;
    }
    expect(lines, "endmodule")
}

/// Check every connection against the verified, adjacent-stage graphs.
/// Match the complete executable driver and inverse bodies, including every
/// sampling edge, assertion and golden literal. Reject trailing modules.
pub fn validate_balanced_verilog(bench: &DifferentialBench<'_>, text: &str) -> Result<(), String> {
    let pair = bench.pair;
    let mut lines = text.lines();
    for line in library(pair, true).lines() {
        expect(&mut lines, line)?;
    }
    for (design, _, net) in pair.designs() {
        check_design(
            &mut lines,
            &format!("{}_{design}", pair.name),
            net,
            pair.phases,
        )?;
    }
    for block in [library(pair, false), bench_header(pair)?] {
        for line in block.lines() {
            expect(&mut lines, line)?;
        }
    }
    for line in DRIVER.lines() {
        expect(&mut lines, line)?;
    }
    for (i, (input, golden)) in bench.vectors.iter().enumerate() {
        expect(
            &mut lines,
            &format!("    check_vector({i}, {input}, {golden});"),
        )?;
    }
    if !lines.eq(FINISH.lines()) {
        return Err("incomplete testbench or extra Verilog".into());
    }
    Ok(())
}
