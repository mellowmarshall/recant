use super::*;
use crate::adiabatic::{AdiabaticCellKind as Kind, AdiabaticFamily};
use crate::adiabatic_emit::push_json_escaped;
use crate::physical_spec::{PhysicalTarget, PhysicalTargetSpec};
use crate::spatial_bridge::{BridgePhysical, BridgeReport};
use recant_mir::spatial::LinkKind;
use std::fmt::Write;

/// Exact counts in the 2LAL datapath mapping. One Buffer per stored
/// pair, one Mux2 per bit of a data selection, and the lowered pipeline
/// cells at their assigned phases. A wire is a single driven rail at a
/// cell output. Excludes reset, sequencer, FIFO control and analog PHY.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resources {
    /// Register, slot and pipeline buffer pairs.
    pub latches: u64,
    /// Cell instances including buffers and rail swaps.
    pub gates: u64,
    /// Physical output rails.
    pub wires: u64,
    /// MOSFETs according to the crate's Lal2 cell library.
    pub transistors: u64,
    /// Cells on phi0 through phi3. State capture uses phi0.
    pub phases: [u64; 4],
    /// Full activity switching proxy in joules at 1 V.
    pub switching_j: f64,
    /// RC energy for forward words including endpoint and storage loads.
    pub link_j: f64,
}

impl Resources {
    fn add(&mut self, kind: Kind, count: u64, phase: usize) {
        let mos = count * kind.transistor_count(AdiabaticFamily::Lal2);
        self.gates += count;
        self.wires += 2 * count;
        self.transistors += mos;
        self.phases[phase] += count;
        let preset = PhysicalTargetSpec::new(PhysicalTarget::Adiabatic2Lal4Phase);
        let cap = if kind == Kind::Buffer {
            self.latches += count;
            count as f64 * preset.buffer_cap_f
        } else {
            mos as f64 * preset.unit_gate_cap_f
        };
        self.switching_j += 0.5 * cap;
    }

    fn accumulate(&mut self, other: &Self) {
        self.latches += other.latches;
        self.gates += other.gates;
        self.wires += other.wires;
        self.transistors += other.transistors;
        for (a, b) in self.phases.iter_mut().zip(other.phases) {
            *a += b;
        }
        self.switching_j += other.switching_j;
        self.link_j += other.link_j;
    }

    fn json(&self, out: &mut String) {
        let _ = write!(
            out,
            r#"{{"latches":{},"gates":{},"wires":{},"transistors":{},"phases":{:?},"switching_j":{:e},"link_j":{:e}}}"#,
            self.latches,
            self.gates,
            self.wires,
            self.transistors,
            self.phases,
            self.switching_j,
            self.link_j
        );
    }

    fn row(&self, out: &mut String, label: &str) {
        let _ = writeln!(
            out,
            "| {label} | {} | {} | {} | {} | {:?} | {:.5e} | {:.5e} |",
            self.latches,
            self.gates,
            self.wires,
            self.transistors,
            self.phases,
            self.switching_j,
            self.link_j
        );
    }
}

struct Row {
    label: String,
    kind: &'static str,
    id: u32,
    link: Option<LinkKind>,
    counts: Resources,
}

/// Deterministic per-component and whole-network accounting.
pub struct ClusterReport {
    name: String,
    cycles: usize,
    rows: Vec<Row>,
    total: Resources,
    energy: [f64; 4],
}

impl SpatialCluster {
    /// Both directions are physically present. Transfers are charged for
    /// one forward traversal. A bridge has one direction mux and a binary
    /// tree of N-1 read muxes per bit, in addition to N stored pairs.
    pub fn report(&self) -> Result<ClusterReport> {
        let mut rows = Vec::new();
        for r in self.islands.values() {
            let mut counts = Resources::default();
            counts.add(Kind::Buffer, 32 * r.local_words as u64, 0);
            for (_, _, action) in self.actions().filter(|(owner, ..)| *owner == r.id) {
                match action {
                    Action::Compute { net, regs } => {
                        for stage in &net.stages {
                            for cell in &stage.cells {
                                counts.add(cell.kind, 1, stage.phase.index());
                            }
                        }
                        counts.add(Kind::Mux2, 32 * regs.len() as u64, 0);
                    }
                    Action::Move {
                        channel,
                        reg: Some(_),
                        port,
                        ..
                    } => {
                        counts.add(Kind::Mux2, 32, 0);
                        if port.pushes() {
                            counts.add(Kind::Mux2, self.links[channel].spec.word_bits as u64, 0);
                        }
                    }
                    Action::Move { reg: None, .. } => {}
                }
            }
            rows.push(Row {
                label: r.name.clone(),
                kind: "island",
                id: r.id.0,
                link: None,
                counts,
            });
        }
        let mut energy = [0.0; 4];
        for link in self.links.values() {
            let s = &link.spec;
            let ch = &link.channel;
            let mut counts = Resources::default();
            let slots = (s.capacity * s.word_bits) as u64;
            counts.add(Kind::Buffer, slots, 0);
            counts.add(Kind::Mux2, s.word_bits as u64, 1);
            counts.add(Kind::Mux2, slots - s.word_bits as u64, 3);
            let report = BridgeReport::new(&ch.name, s, BridgePhysical::new(s.link))
                .map_err(Error::Bridge)?;
            let transfers = self
                .steps
                .iter()
                .filter(|step| {
                    matches!(step.forward,
                Action::Move {channel,port:Port::Send,..} if channel==ch.id)
                })
                .count();
            counts.link_j = report.word_energy_j() * transfers as f64;
            for (kind, value) in LinkKind::ALL.into_iter().zip(&mut energy) {
                if kind == ch.link {
                    *value += counts.link_j;
                }
            }
            rows.push(Row {
                label: ch.name.clone(),
                kind: "bridge",
                id: ch.id.0,
                link: Some(ch.link),
                counts,
            });
        }
        let mut total = Resources::default();
        for row in &rows {
            total.accumulate(&row.counts);
        }
        Ok(ClusterReport {
            name: self.name.clone(),
            cycles: self.forward_cycles(),
            rows,
            total,
            energy,
        })
    }
}

fn escaped(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_alphanumeric() || c == ' ' || c == '-' {
            out.push(c);
        } else {
            let _ = write!(out, "&#{};", c as u32);
        }
    }
    out
}

impl ClusterReport {
    /// Sum over island and bridge data paths.
    pub fn total(&self) -> &Resources {
        &self.total
    }

    /// Stable RFC 8259 document with SI units and provenance.
    pub fn json(&self) -> String {
        let mut out = format!(
            r#"{{"name":"{}","provenance":"{}","forward_cycles":{},"components":["#,
            self.name,
            PhysicalTargetSpec::PROVENANCE,
            self.cycles
        );
        for (i, row) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, r#"{{"kind":"{}","id":{},"label":"#, row.kind, row.id);
            push_json_escaped(&mut out, &row.label);
            if let Some(link) = row.link {
                let _ = write!(out, r#","link":"{}""#, link.name());
            }
            out.push_str(",\"resources\":");
            row.counts.json(&mut out);
            out.push('}');
        }
        out.push_str("],\"link_energy_j\":{");
        for (i, (kind, value)) in LinkKind::ALL.into_iter().zip(self.energy).enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, r#""{}":{value:e}"#, kind.name());
        }
        out.push_str("},\"total\":");
        self.total.json(&mut out);
        out.push_str("}\n");
        out
    }

    /// Markdown table with the physical assumptions next to the estimates.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "## {} — {}\n\n{} forward cycles. Counts cover the 2LAL datapath in both directions, excluding reset, control and analog PHY. Switching assumes one full activation per cell at 1 V. Link energy covers forward transfers.\n\n",
            escaped(&self.name),
            PhysicalTargetSpec::PROVENANCE,
            self.cycles
        );
        out.push_str("| Component | Latch pairs | Gates | Wires | MOSFETs | Phases 0–3 | Switching (J) | Links (J) |\n|---|---:|---:|---:|---:|---|---:|---:|\n");
        for row in &self.rows {
            let mut label = format!("{} {} {}", row.kind, row.id, escaped(&row.label));
            if let Some(link) = row.link {
                let _ = write!(label, " ({})", link.name());
            }
            row.counts.row(&mut out, &label);
        }
        self.total.row(&mut out, "Total");
        out.push('\n');
        for (kind, value) in LinkKind::ALL.into_iter().zip(self.energy) {
            let _ = writeln!(out, "- {} {value:.5e} J", kind.name());
        }
        out
    }
}
