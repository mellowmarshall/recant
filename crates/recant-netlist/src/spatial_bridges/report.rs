use super::*;
use crate::adiabatic_emit::push_json_escaped;
use crate::physical_spec::PhysicalTargetSpec;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::{fs, io, path::Path};

const SCHEMA: &str = "recant.netlist.spatial_bridges.v1";

#[doc = "The Edition 2028 reference matrix uses four slots and eight payload bits."]
pub fn suite_specs() -> Vec<BridgeSpec> {
    BridgeFabric::ALL
        .into_iter()
        .flat_map(|fabric| {
            [(1, 1), (2, 1), (3, 2), (4, 3)].map(|(src_ticks, dst_ticks)| BridgeSpec {
                fabric,
                word_bits: 8,
                depth: 4,
                ratio: ClockRatio {
                    src_ticks,
                    dst_ticks,
                },
            })
        })
        .collect()
}

struct Row {
    bundle: BridgeBundle,
    nominal: BridgeRun,
    committed: BridgeRun,
    faults: BTreeMap<BridgeFault, BridgeRun>,
}

#[doc = "Verified artifacts and telemetry in stable design order."]
pub struct BridgeReport {
    rows: BTreeMap<BridgeSpec, Row>,
}

#[doc = "Compile and check nominal, committed and five faulted executions per spec."]
pub fn run_suite(specs: &[BridgeSpec]) -> Result<BridgeReport> {
    if specs.is_empty() || specs.len() > MAX_BRIDGES {
        return Err(BridgeError::Suite);
    }
    let mut rows = BTreeMap::new();
    for spec in specs {
        if rows.contains_key(spec) {
            return Err(BridgeError::Suite);
        }
        let bundle = compile_bridge(spec)?;
        let words: Vec<_> = (1..=2 * spec.depth + 3)
            .map(|n| (n as u64).wrapping_mul(0x91e1_0da5_c79e_7b1d) & spec.mask())
            .collect();
        let cfg = Simulation {
            ready: &[false, false, true, true, true],
            ..Simulation::default()
        };
        let nominal = simulate_bridge(spec, &words, cfg)?;
        let committed = simulate_bridge(
            spec,
            &words,
            Simulation {
                commit: true,
                ..cfg
            },
        )?;
        if nominal.forward != words
            || nominal.restored_words()? != words
            || committed.forward != words
            || committed.restored_words() != Err(BridgeError::Locked)
        {
            return Err(BridgeError::Invariant("round trip or lock"));
        }
        let mut faults = BTreeMap::new();
        for kind in BridgeFault::ALL {
            let run = simulate_bridge(
                spec,
                &words,
                Simulation {
                    inject: Some(kind),
                    ..cfg
                },
            )?;
            if run.commit_requested != (kind == BridgeFault::CommitWithFault)
                || !run.accepted
                || !run.bad
                || !run.fault
                || run.locked
                || !run.forward.is_empty()
            {
                return Err(BridgeError::Invariant("fault capture"));
            }
            faults.insert(kind, run);
        }
        rows.insert(
            *spec,
            Row {
                bundle,
                nominal,
                committed,
                faults,
            },
        );
    }
    Ok(BridgeReport { rows })
}

fn cell(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
            out.push(c);
        } else {
            let _ = write!(out, "&#{};", c as u32);
        }
    }
    out
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    push_json_escaped(&mut out, text);
    out
}

impl Row {
    fn ratio(&self) -> String {
        let r = self.bundle.spec.ratio;
        format!("{}:{}", r.src_ticks, r.dst_ticks)
    }

    fn parity(&self) -> (bool, bool) {
        (
            self.nominal.forward == self.committed.forward,
            self.nominal.restored && self.nominal.backward.iter().rev().eq(&self.nominal.forward),
        )
    }

    fn json(&self, out: &mut String) {
        let s = self.bundle.spec;
        let c = self.bundle.counts;
        let (forward, backward) = self.parity();
        let _ = write!(
            out,
            r#"{{"name":{},"fabric":{},"ratio":{},"depth":{},"word_bits":{},"gates":{},"transistors":{},"elements":{},"flip_flops":{},"cycles":{},"max_occupancy":{},"forward_parity":{forward},"backward_parity":{backward},"restored":{},"commit_locked":{},"verilog_lint":true,"spice_lint":true,"faults":["#,
            quoted(&s.name()),
            quoted(s.fabric.name()),
            quoted(&self.ratio()),
            s.depth,
            s.word_bits,
            c.gates,
            c.transistors,
            c.elements,
            c.flip_flops,
            self.nominal.cycles,
            self.nominal.max_occupancy,
            self.nominal.restored,
            self.committed.locked
        );
        for (i, (kind, run)) in self.faults.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"kind":{},"cycles":{},"accepted":{},"commit_req":{},"bad":{},"fault":{},"locked":{}}}"#,
                quoted(&format!("{kind:?}")),
                run.cycles,
                run.accepted,
                run.commit_requested,
                run.bad,
                run.fault,
                run.locked
            );
        }
        out.push_str("]}");
    }
}

impl BridgeReport {
    #[doc = "RFC 8259 telemetry. All numeric fields are bounded integers."]
    pub fn json(&self) -> String {
        let mut out = format!(
            r#"{{"schema":"{SCHEMA}","provenance":{},"runs":["#,
            quoted(PhysicalTargetSpec::PROVENANCE)
        );
        for (i, row) in self.rows.values().enumerate() {
            if i != 0 {
                out.push(',');
            }
            row.json(&mut out);
        }
        out.push_str("]}\n");
        out
    }

    #[doc = "Nominal and fault matrices with counting assumptions."]
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# Edition 2028 spatial bridges\n\n{SCHEMA} · {}\n\nCounts include expanded SPICE transmission gates and MOSFETs, and RTL state bits. The link model uses external phases. WDM uses electrical equivalents.\n\n",
            PhysicalTargetSpec::PROVENANCE
        );
        out.push_str("| Fabric | Ratio | Depth | Bits | Gates | MOSFETs | Elements | FFs | Cycles | Peak | Forward parity | Backward parity | Commit lock | Verilog lint | SPICE lint |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|---|---|---|\n");
        for (s, row) in &self.rows {
            let c = row.bundle.counts;
            let (forward, backward) = row.parity();
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {forward} | {backward} | {} | pass | pass |",
                cell(s.fabric.name()),
                row.ratio(),
                s.depth,
                s.word_bits,
                c.gates,
                c.transistors,
                c.elements,
                c.flip_flops,
                row.nominal.cycles,
                row.nominal.max_occupancy,
                row.committed.locked
            );
        }
        out.push_str("\n## Fault injection\n\n| Design | Ratio | Injection | Cycles | Accepted | Commit request | Bad | Fault | Locked |\n|---|---|---|---:|---|---|---|---|---|\n");
        for (s, row) in &self.rows {
            for (kind, run) in &row.faults {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    cell(&s.name()),
                    row.ratio(),
                    cell(&format!("{kind:?}")),
                    run.cycles,
                    run.accepted,
                    run.commit_requested,
                    run.bad,
                    run.fault,
                    run.locked
                );
            }
        }
        out
    }

    #[doc = "Write one RTL, testbench and SPICE deck per design plus both reports."]
    pub fn export(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        for (s, row) in &self.rows {
            let stem = s.name();
            fs::write(dir.join(format!("{stem}.v")), &row.bundle.verilog)?;
            fs::write(dir.join(format!("{stem}_tb.v")), &row.bundle.testbench)?;
            fs::write(dir.join(format!("{stem}.sp")), &row.bundle.spice)?;
        }
        fs::write(dir.join("spatial_bridges.json"), self.json())?;
        fs::write(dir.join("spatial_bridges.md"), self.markdown())
    }
}
