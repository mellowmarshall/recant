use super::{BridgePhysical, BridgeSpec, spice::Path};
use crate::adiabatic_emit::push_json_escaped;
use crate::multiarch_report::markdown_text;
use crate::physical_spec::PhysicalTargetSpec;
use std::fmt::Write;

/// [I] UNCALIBRATED estimates for a single bridge. The digital core model
/// charges six gate equivalents per register bit, two per rail mux input,
/// four per slot decoder and 32 for handshake control. Area assumes 0.5
/// square micrometers per gate equivalent, excluding the medium and PHY.
/// Energy charges one rail per bit from spacer and returns it to spacer.
/// Latency is the Elmore delay of one RC path, ignoring the bleed resistor.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeReport {
    label: String,
    spec: BridgeSpec,
    storage_rails: usize,
    gates: usize,
    eoe: usize,
    total_cap_f: f64,
    energy_j: f64,
    latency_s: f64,
}

impl BridgeReport {
    pub(crate) fn word_energy_j(&self) -> f64 {
        self.energy_j
    }

    /// Evaluate the same loads as the subcircuit. Labels are display text.
    pub fn new(label: &str, spec: &BridgeSpec, cfg: BridgePhysical) -> Result<Self, &'static str> {
        let path = Path::new(spec, cfg)?;
        let storage_rails = 2 * spec.word_bits * spec.capacity;
        let register_bits = storage_rails + 2 * spec.pointer_bits() + spec.count_bits();
        let gates = 6 * register_bits + 2 * storage_rails + 4 * spec.capacity + 32;
        Ok(Self {
            label: label.into(),
            spec: spec.clone(),
            storage_rails,
            gates,
            eoe: path.eoe,
            total_cap_f: path.total_cap_f,
            energy_j: path.energy_j,
            latency_s: path.latency_s,
        })
    }

    fn area_um2(&self) -> f64 {
        self.gates as f64 * 0.5
    }

    fn write_json(&self, out: &mut String) {
        let s = &self.spec;
        out.push_str(r#"{"label":"#);
        push_json_escaped(out, &self.label);
        let _ = write!(
            out,
            r#","name":"{}","link":"{}","src_domain":"{}","dst_domain":"{}","word_bits":{},"capacity":{},"allow_commit_horizon":{},"storage_rails":{},"gate_equivalents":{},"area_um2":{},"eoe_stages":{},"total_cap_f":{},"energy_j":{},"latency_s":{}}}"#,
            s.name,
            s.link.as_str(),
            s.src_domain.as_str(),
            s.dst_domain.as_str(),
            s.word_bits,
            s.capacity,
            s.allow_commit_horizon,
            self.storage_rails,
            self.gates,
            self.area_um2(),
            self.eoe,
            number(self.total_cap_f),
            number(self.energy_j),
            number(self.latency_s)
        );
    }
}

fn number(x: f64) -> String {
    if x == 0.0 {
        "0".into()
    } else {
        format!("{x:e}")
    }
}

/// Stable RFC 8259 comparison in the supplied order.
pub fn bridges_json(reports: &[BridgeReport]) -> String {
    let mut out = format!(
        r#"{{"provenance":"{}","bridges":["#,
        PhysicalTargetSpec::PROVENANCE
    );
    for (i, row) in reports.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        row.write_json(&mut out);
    }
    out.push_str("]}\n");
    out
}

fn cell(label: &str) -> String {
    let mut out = String::new();
    for c in markdown_text(label).chars() {
        if c.is_control() || r"\`*_[]~".contains(c) {
            let _ = write!(out, "&#{};", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

/// Escaped comparison table with units and physical model limitations.
pub fn bridges_markdown(reports: &[BridgeReport]) -> String {
    let mut out = format!(
        "# SPSC bridges {}\n\nCore area excludes the PHY. Energy is per word. Latency is RC delay only.\n\n",
        PhysicalTargetSpec::PROVENANCE
    );
    out.push_str("| Bridge | Link | Source | Destination | Bits | Slots | Commit | Rails | Gates | Area (µm²) | EOE | Load (F) | Energy (J) | Latency (s) |\n");
    out.push_str("|---|---|---|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|\n");
    for row in reports {
        let s = &row.spec;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:.4e} | {:.4e} | {:.4e} |",
            cell(&row.label),
            s.link.as_str(),
            s.src_domain.as_str(),
            s.dst_domain.as_str(),
            s.word_bits,
            s.capacity,
            s.allow_commit_horizon,
            row.storage_rails,
            row.gates,
            row.area_um2(),
            row.eoe,
            row.total_cap_f,
            row.energy_j,
            row.latency_s
        );
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn signed_zero_is_canonical() {
        assert_eq!(super::number(-0.0), "0");
    }
}
