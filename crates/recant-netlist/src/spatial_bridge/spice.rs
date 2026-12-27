use super::{BridgeDomain, BridgeLinkKind, BridgeSpec};
use crate::physical_spec::PhysicalTargetSpec;
use std::fmt::Write;

/// [I] UNCALIBRATED lumped per-rail parameters. Use one preset per link.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BridgePhysical {
    /// Supply swing, volts.
    pub vdd_v: f64,
    /// Load per storage rail, farads.
    pub slot_cap_f: f64,
    /// Transport resistance, ohms.
    pub link_ohm: f64,
    /// Transport capacitance, farads.
    pub link_cap_f: f64,
    /// Load of one serial endpoint, farads.
    pub transceiver_cap_f: f64,
    /// Load of one electrical/optical conversion, farads.
    pub converter_cap_f: f64,
}

impl BridgePhysical {
    /// Illustrative equivalent electrical loads, including a WDM path proxy.
    pub fn new(link: BridgeLinkKind) -> Self {
        let (link_ohm, link_cap_f) = match link {
            BridgeLinkKind::SyncWire => (20.0, 5e-15),
            BridgeLinkKind::HybridBond => (2.0, 2e-15),
            BridgeLinkKind::SerDes => (50.0, 40e-15),
            BridgeLinkKind::OpticalWdm => (30.0, 10e-15),
        };
        Self {
            vdd_v: 1.0,
            slot_cap_f: 2e-15,
            link_ohm,
            link_cap_f,
            transceiver_cap_f: 25e-15,
            converter_cap_f: 50e-15,
        }
    }

    /// Validate every parameter, including unused endpoint loads.
    pub fn validate(&self) -> Result<(), &'static str> {
        positive(&[
            self.vdd_v,
            self.slot_cap_f,
            self.link_ohm,
            self.link_cap_f,
            self.transceiver_cap_f,
            self.converter_cap_f,
        ])
    }
}

fn positive(values: &[f64]) -> Result<(), &'static str> {
    if values.iter().all(|x| x.is_finite() && *x > 0.0) {
        Ok(())
    } else {
        Err("nonpositive or nonfinite bridge parameter or derived load")
    }
}

pub(super) struct Path {
    stages: Vec<(&'static str, f64, f64)>,
    storage_f: f64,
    pub(super) eoe: usize,
    pub(super) total_cap_f: f64,
    pub(super) energy_j: f64,
    pub(super) latency_s: f64,
}

impl Path {
    pub(super) fn new(spec: &BridgeSpec, cfg: BridgePhysical) -> Result<Self, &'static str> {
        spec.validate()?;
        cfg.validate()?;
        let serial = spec.link == BridgeLinkKind::SerDes;
        let optical = spec.link == BridgeLinkKind::OpticalWdm;
        let eo = optical && spec.src_domain != BridgeDomain::Optical;
        let oe = optical && spec.dst_domain != BridgeDomain::Optical;
        let mut stages = Vec::new();
        if eo {
            stages.push(("eo", 100.0, cfg.converter_cap_f));
        }
        if serial {
            stages.push(("tx", 50.0, cfg.transceiver_cap_f));
        }
        stages.push((spec.link.as_str(), cfg.link_ohm, cfg.link_cap_f));
        if serial {
            stages.push(("rx", 50.0, cfg.transceiver_cap_f));
        }
        if oe {
            stages.push(("oe", 100.0, cfg.converter_cap_f));
        }

        let storage_f = spec.capacity as f64 * cfg.slot_cap_f;
        let mut cap = storage_f;
        let mut resistance = 0.0;
        let mut latency_s = 0.0;
        for &(_, r, c) in &stages {
            resistance += r;
            latency_s += resistance * c;
            cap += c;
        }
        latency_s += resistance * storage_f;
        let total_cap_f = 2.0 * spec.word_bits as f64 * cap;
        let energy_j = 0.5 * total_cap_f * cfg.vdd_v.powi(2);
        positive(&[storage_f, total_cap_f, energy_j, latency_s])?;
        Ok(Self {
            stages,
            storage_f,
            eoe: usize::from(eo) + usize::from(oe),
            total_cap_f,
            energy_j,
            latency_s,
        })
    }

    fn rail(&self, out: &mut String, id: &str) {
        let mut from = format!("in_{id}");
        for (i, &(name, r, c)) in self.stages.iter().enumerate() {
            let to = if i + 1 == self.stages.len() {
                format!("out_{id}")
            } else {
                format!("{name}_{id}")
            };
            let _ = writeln!(out, "R_{name}_{id} {from} {to} {r:e}");
            let _ = writeln!(out, "C_{name}_{id} {to} vss {c:e}");
            from = to;
        }
        let _ = writeln!(out, "C_store_{id} {from} vss {:e}", self.storage_f);
        let _ = writeln!(out, "R_bleed_{id} {from} vss 1e12");
    }
}

/// Emit a behavioral RC subcircuit. Each rail has a DC path to vss and
/// drives the aggregate storage load. Control timing belongs to the RTL.
/// As in `recant-mir::spatial::cost`, `SyncWire`, `HybridBond` and `SerDes`
/// add no optical converters, even at optical endpoints. The two `SerDes`
/// stages model electrical serialization and deserialization.
pub fn emit_bridge_spice(spec: &BridgeSpec, cfg: BridgePhysical) -> Result<String, &'static str> {
    let path = Path::new(spec, cfg)?;
    let name = format!("recant_bridge_{}", spec.name);
    let mut out = format!(
        "* {} {} to {} via {} at {:e} V\n.subckt {name} vss",
        PhysicalTargetSpec::PROVENANCE,
        spec.src_domain.as_str(),
        spec.dst_domain.as_str(),
        spec.link.as_str(),
        cfg.vdd_v,
    );
    for i in 0..spec.word_bits {
        let _ = write!(out, "\n+ in_{i}_t in_{i}_c out_{i}_t out_{i}_c");
    }
    out.push('\n');
    for i in 0..spec.word_bits {
        for rail in ["t", "c"] {
            path.rail(&mut out, &format!("{i}_{rail}"));
        }
    }
    let _ = writeln!(out, ".ends {name}");
    Ok(out)
}
