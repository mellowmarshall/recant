use super::{
    BridgeBundle, BridgeCounts, BridgeError::Structure, BridgeFabric, BridgeSpec, Result, verilog,
};
use crate::physical_spec::PhysicalTargetSpec;
use crate::spatial_bridge::BridgePhysical;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const CELLS: &str = ".model bridge_n NMOS(level=1 VTO=0.3 KP=1e-4)
.model bridge_p PMOS(level=1 VTO=-0.3 KP=5e-5)
.subckt bridge_tg d q en enb vdd vss
Mn q en d vss bridge_n W=4e-6 L=1.8e-7
Mp q enb d vdd bridge_p W=8e-6 L=1.8e-7
.ends bridge_tg
.subckt bridge_2lal d q phi phib vdd vss
X_pass d q phi phib vdd vss bridge_tg
C_hold q vss 2e-15
R_hold q vss 1e12
.ends bridge_2lal
.subckt bridge_s2lal d q sample sampleb store storeb vdd vss
X_master d master sample sampleb vdd vss bridge_2lal
E_buffer drive vss master vss 1
X_slave drive held store storeb vdd vss bridge_2lal
E_read q vss held vss 1
.ends bridge_s2lal
";

pub(super) fn counts(s: BridgeSpec) -> BridgeCounts {
    let rails = 2 * (s.word_bits + 1);
    let lanes = if s.fabric == BridgeFabric::SerDes {
        2
    } else {
        rails
    };
    let extra = match s.fabric {
        BridgeFabric::Wire => 0,
        BridgeFabric::HybridBond => 1,
        BridgeFabric::SerDes | BridgeFabric::Wdm => 2,
    };
    let gates = rails * (6 * s.depth + 2);
    BridgeCounts {
        gates,
        transistors: 2 * gates,
        elements: rails * (24 * s.depth + 7) + lanes * (4 + extra),
        flip_flops: verilog::flip_flops(s),
    }
}

fn link(out: &mut String, s: BridgeSpec, lane: &str) {
    let model = BridgePhysical::new(s.fabric.link());
    let inductance = match s.fabric {
        BridgeFabric::Wire => "2e-10",
        BridgeFabric::HybridBond => "1e-11",
        BridgeFabric::SerDes => "1e-9",
        BridgeFabric::Wdm => "5e-11",
    };
    let _ = writeln!(
        out,
        "R_bias_{lane} tx_{lane} vss 1e12
R_{}_{lane} tx_{lane} series_{lane} {:e}
L_link_{lane} series_{lane} rx_{lane} {inductance}
C_link_{lane} rx_{lane} vss {:e}",
        s.fabric.name(),
        model.link_ohm,
        model.link_cap_f
    );
    match s.fabric {
        BridgeFabric::Wire => {}
        BridgeFabric::HybridBond => {
            let _ = writeln!(out, "C_pad_esd_{lane} tx_{lane} vss 3e-15");
        }
        BridgeFabric::SerDes | BridgeFabric::Wdm => {
            let (tx, rx, cap) = if s.fabric == BridgeFabric::SerDes {
                ("serializer", "deserializer", model.transceiver_cap_f)
            } else {
                ("modulator", "detector", model.converter_cap_f)
            };
            let _ = writeln!(
                out,
                "C_{tx}_{lane} tx_{lane} vss {cap:e}
C_{rx}_{lane} rx_{lane} vss {cap:e}"
            );
        }
    }
}

pub(super) fn emit(s: BridgeSpec) -> String {
    let name = s.name();
    let mut out = format!(
        "* {} {} electrical equivalent at 1 V
* External one-hot sample, store and read phases for the forward and return banks
* Last pair carries odd parity. Drive complementary launch and capture phases per beat
{CELLS}.subckt {name} vdd vss\n",
        PhysicalTargetSpec::PROVENANCE,
        s.fabric.name()
    );
    let mut body = String::new();
    let serial = s.fabric == BridgeFabric::SerDes;
    for bank in ["fwd", "rev"] {
        for slot in 0..s.depth {
            let k = format!("{bank}_{slot}");
            let _ = writeln!(
                out,
                "+ sample_{k} sampleb_{k} store_{k} storeb_{k} read_{k} readb_{k}"
            );
        }
    }
    for i in 0..=s.word_bits {
        let beat = if serial { i } else { 0 };
        if i == beat {
            let _ = writeln!(
                out,
                "+ launch_{beat} launchb_{beat} capture_{beat} captureb_{beat}"
            );
        }
        for rail in ["t", "f"] {
            let id = format!("{i}_{rail}");
            let lane = if serial { rail } else { &id };
            let _ = writeln!(out, "+ in_{id} out_{id}");
            for bank in ["fwd", "rev"] {
                for slot in 0..s.depth {
                    let k = format!("{bank}_{slot}");
                    let q = format!("slot_{k}_{id}");
                    let _ = writeln!(body, "X_{q} in_{id} {q} sample_{k} sampleb_{k} store_{k} storeb_{k} vdd vss bridge_s2lal
X_read_{k}_{id} {q} bus_{id} read_{k} readb_{k} vdd vss bridge_tg");
                }
            }
            let _ = writeln!(
                body,
                "R_bus_{id} bus_{id} vss 1e12
X_mux_{id} bus_{id} tx_{lane} launch_{beat} launchb_{beat} vdd vss bridge_tg
X_demux_{id} rx_{lane} out_{id} capture_{beat} captureb_{beat} vdd vss bridge_2lal"
            );
            if !serial || i == 0 {
                link(&mut body, s, lane);
            }
        }
    }
    out.push_str(&body);
    let _ = writeln!(out, ".ends {name}");
    out
}

#[derive(Default, Clone, Copy)]
struct Devices {
    mos: usize,
    elements: usize,
}

#[derive(Default)]
struct Circuit<'a> {
    pins: BTreeSet<&'a str>,
    devices: BTreeSet<&'a str>,
    nodes: BTreeSet<&'a str>,
    driven: BTreeSet<&'a str>,
    paths: BTreeMap<&'a str, Vec<&'a str>>,
    count: Devices,
}

impl<'a> Circuit<'a> {
    fn device(
        &mut self,
        fields: &[&'a str],
        cells: &BTreeMap<&str, (usize, Devices)>,
    ) -> Result<()> {
        let name = fields[0];
        if !self.devices.insert(name) {
            return Err(Structure("duplicate device"));
        }
        let pins = &fields[1..];
        self.count.elements = self
            .count
            .elements
            .checked_add(1)
            .ok_or(Structure("element count"))?;
        match (name.as_bytes()[0], pins) {
            (
                b'M',
                [
                    q,
                    gate,
                    d,
                    bulk,
                    "bridge_n" | "bridge_p",
                    "W=4e-6" | "W=8e-6",
                    "L=1.8e-7",
                ],
            ) => {
                self.nodes.extend([*q, *gate, *d, *bulk]);
                self.count.mos = self
                    .count
                    .mos
                    .checked_add(1)
                    .ok_or(Structure("MOS count"))?;
            }
            (b'E', [q, "vss", d, "vss", "1"]) => {
                self.nodes.extend([*q, *d, "vss"]);
                self.driven.insert(q);
            }
            (b'R' | b'L' | b'C', [a, b, value]) => {
                let x = value
                    .parse::<f64>()
                    .map_err(|_| Structure("numeric value"))?;
                if !x.is_finite() || x <= 0.0 || a == b {
                    return Err(Structure("passive element"));
                }
                self.nodes.extend([*a, *b]);
                if !name.starts_with('C') {
                    self.paths.entry(a).or_default().push(b);
                    self.paths.entry(b).or_default().push(a);
                }
            }
            (b'X', [args @ .., cell]) => {
                let (arity, sub) = cells.get(cell).ok_or(Structure("unresolved cell"))?;
                if *arity != args.len() || args.len() < 2 {
                    return Err(Structure("cell pin count"));
                }
                self.nodes.extend(args);
                if matches!(*cell, "bridge_2lal" | "bridge_s2lal") {
                    self.driven.insert(args[1]);
                }
                self.count.mos = self
                    .count
                    .mos
                    .checked_add(sub.mos)
                    .ok_or(Structure("MOS count"))?;
                self.count.elements = self
                    .count
                    .elements
                    .checked_add(sub.elements - 1)
                    .ok_or(Structure("expanded elements"))?;
            }
            _ => return Err(Structure("SPICE element")),
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(usize, Devices)> {
        if self.devices.is_empty() || !self.pins.is_subset(&self.nodes) {
            return Err(Structure("unused pin or empty cell"));
        }
        let mut frontier: Vec<_> = self.driven.iter().copied().collect();
        while let Some(n) = frontier.pop() {
            for &next in self.paths.get(n).into_iter().flatten() {
                if self.driven.insert(next) {
                    frontier.push(next);
                }
            }
        }
        if !self.nodes.is_subset(&self.driven) {
            return Err(Structure("floating node"));
        }
        Ok((self.pins.len(), self.count))
    }
}

pub(super) fn check(b: &BridgeBundle) -> Result<()> {
    let mut cells = BTreeMap::new();
    let mut current = None;
    let mut circuit = Circuit::default();
    for line in b.spice.lines() {
        let tokens: Vec<_> = line.split_whitespace().collect();
        match tokens.as_slice() {
            ["*" | ".model", ..] if current.is_none() => {}
            [".subckt", name, ..] if current.is_none() && !cells.contains_key(name) => {
                current = Some(*name);
            }
            ["+", ..] if current.is_some() && circuit.devices.is_empty() => {}
            [".ends", name] if current.take() == Some(*name) => {
                cells.insert(*name, std::mem::take(&mut circuit).finish()?);
                continue;
            }
            [name, ..] if current.is_some() && !name.starts_with('.') => {
                circuit.device(&tokens, &cells)?;
                continue;
            }
            _ => return Err(Structure("subcircuit boundary")),
        }
        if current.is_some() {
            let start = if tokens[0] == "+" { 1 } else { 2 };
            for &pin in &tokens[start..] {
                if !circuit.pins.insert(pin) {
                    return Err(Structure("duplicate pin"));
                }
                if !pin.starts_with("out_") {
                    circuit.driven.insert(pin);
                }
            }
        }
    }
    let (_, count) = cells
        .get(b.spec.name().as_str())
        .ok_or(Structure("missing bridge"))?;
    if current.is_some()
        || count.mos != b.counts.transistors
        || count.elements != b.counts.elements
        || b.spice != emit(b.spec)
    {
        return Err(Structure("SPICE topology, counts or values"));
    }
    Ok(())
}
