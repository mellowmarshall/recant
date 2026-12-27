#![doc = "Deterministic SPICE .subckt emitter and independent structural parser for 4-link spatial interconnects."]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::extract::{LinkParasitics, LinkPiSegment};
use super::{PROVENANCE, SpatialLinkAssembly, SpatialLinkType};

/// Independently parsed electrical summary for one emitted `.subckt`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedSubckt {
    /// Emitted subcircuit name.
    pub name: String,
    /// Declared pins excluding `vss`.
    pub pins: Vec<String>,
    /// Number of parsed resistor elements.
    pub resistor_count: usize,
    /// Number of parsed capacitor elements.
    pub capacitor_count: usize,
    /// Recomputed primary-channel series resistance in Ω.
    pub channel_r_ohm: f64,
    /// Recomputed primary-channel total capacitance to `vss` in fF.
    pub channel_c_ff: f64,
    /// Recomputed primary-channel distributed Elmore delay in ps.
    pub channel_elmore_ps: f64,
}

pub(crate) fn sanitize_ident(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep {
            out.push('_');
            prev_sep = true;
        }
        if out.len() >= 24 {
            break;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "id".into()
    } else {
        trimmed.into()
    }
}

pub(crate) fn subckt_suffix(design: &str, link: &str) -> u64 {
    design
        .bytes()
        .chain([0xff])
        .chain(link.bytes())
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
}

fn valid_identifier(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub(crate) fn sanitize_comment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | '\u{2028}' | '\u{2029}') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn fmt_sci(v: f64) -> String {
    let clean = if v == 0.0 { 0.0 } else { v };
    format!("{clean:e}")
}

fn emit_ladder(
    out: &mut String,
    prefix: &str,
    in_pin: &str,
    out_pin: &str,
    segments: &[LinkPiSegment],
    load_cap_ff: f64,
) {
    let last_node = segments.len();
    let node_name = |id: usize| -> String {
        if id == 0 {
            in_pin.into()
        } else if id == last_node {
            out_pin.into()
        } else {
            format!("{prefix}_n{id}")
        }
    };
    for (k, seg) in segments.iter().enumerate() {
        let a = node_name(seg.from);
        let b = node_name(seg.to);
        let _ = writeln!(out, "R{prefix}_{k} {a} {b} {}", fmt_sci(seg.r_ohm));
        if seg.half_c_ff > 0.0 {
            let c_f = seg.half_c_ff * 1e-15;
            let _ = writeln!(out, "C{prefix}_{k}a {a} vss {}", fmt_sci(c_f));
            let _ = writeln!(out, "C{prefix}_{k}b {b} vss {}", fmt_sci(c_f));
        }
    }
    let _ = writeln!(
        out,
        "C{prefix}_load {out_pin} vss {}",
        fmt_sci(load_cap_ff * 1e-15)
    );
}

impl SpatialLinkAssembly {
    /// Emit a deterministic, collision-free SPICE `.subckt` deck covering all routed links.
    pub fn spice(&self) -> String {
        let bench_slug = sanitize_ident(&self.name);
        self.link_spice(|idx, name| {
            let link_slug = sanitize_ident(name);
            let suffix = subckt_suffix(&self.name, name);
            format!("sl_{bench_slug}_{link_slug}_l{idx}_{suffix:016x}")
        })
    }

    pub(crate) fn link_spice(&self, name_for: impl Fn(usize, &str) -> String) -> String {
        let bench_comment = sanitize_comment(&self.name);
        let mut out = format!(
            "* {PROVENANCE} 4-link spatial interconnect distributed RC subcircuits\n* benchmark {bench_comment} | links={} | units: ohms and farads\n\n",
            self.links.len()
        );
        for (idx, link) in self.links.iter().enumerate() {
            let subckt_name = name_for(idx, &link.spec.name);
            let p: &LinkParasitics = &link.parasitics;
            let _ = writeln!(
                out,
                "* link {} | type={} | lanes={} | length_um={:.3} | loss_db={:.6}",
                sanitize_comment(&link.spec.name),
                link.spec.kind.as_str(),
                link.spec.lanes,
                if p.total_length_um == 0.0 {
                    0.0
                } else {
                    p.total_length_um
                },
                if p.insertion_loss_db == 0.0 {
                    0.0
                } else {
                    p.insertion_loss_db
                }
            );
            match link.spec.kind {
                SpatialLinkType::SerDes => {
                    let _ = writeln!(out, ".subckt {subckt_name} in_p in_n out_p out_n vss");
                    emit_ladder(
                        &mut out,
                        "p",
                        "in_p",
                        "out_p",
                        &p.pi_segments,
                        p.load_cap_ff,
                    );
                    emit_ladder(
                        &mut out,
                        "n",
                        "in_n",
                        "out_n",
                        &p.pi_segments,
                        p.load_cap_ff,
                    );
                    let _ = writeln!(out, ".ends {subckt_name}\n");
                }
                SpatialLinkType::SyncWire
                | SpatialLinkType::HybridBond
                | SpatialLinkType::OpticalWdm => {
                    let _ = writeln!(out, ".subckt {subckt_name} in out vss");
                    emit_ladder(&mut out, "s", "in", "out", &p.pi_segments, p.load_cap_ff);
                    let _ = writeln!(out, ".ends {subckt_name}\n");
                }
            }
        }
        out
    }
}

pub(crate) struct OpenCircuit {
    pub(crate) name: String,
    pub(crate) pins: Vec<String>,
    elements: BTreeSet<String>,
    pub(crate) edges: BTreeMap<String, Vec<(String, f64)>>,
    pub(crate) caps: BTreeMap<String, Vec<f64>>,
    pub(crate) nodes: BTreeSet<String>,
    resistor_count: usize,
    capacitor_count: usize,
}

impl OpenCircuit {
    fn add_element(&mut self, fields: &[&str]) -> Result<(), String> {
        let [id, a, b, raw_val] = *fields else {
            return Err(format!("invalid SPICE element line: {fields:?}"));
        };
        if ![id, a, b].into_iter().all(valid_identifier) {
            return Err(format!("invalid SPICE identifier on {id}"));
        }
        if !self.elements.insert(id.to_ascii_lowercase()) {
            return Err(format!("duplicate SPICE element {id} in {}", self.name));
        }
        if raw_val.starts_with("-0.0") || raw_val.starts_with('-') {
            return Err(format!("negative SPICE value {raw_val} on {id}"));
        }
        let val: f64 = raw_val
            .parse()
            .map_err(|_| format!("unparseable SPICE value {raw_val} on {id}"))?;
        if !val.is_finite() || val <= 0.0 {
            return Err(format!("non-positive or non-finite value {val} on {id}"));
        }
        if a == b || a == "vss" {
            return Err(format!("invalid terminal connection {a} -> {b} on {id}"));
        }
        self.nodes.insert(a.to_string());
        match id.chars().next() {
            Some('R') => {
                if b == "vss" {
                    return Err(format!("series resistor {id} shorted to vss"));
                }
                self.nodes.insert(b.to_string());
                self.edges
                    .entry(a.to_string())
                    .or_default()
                    .push((b.to_string(), val));
                self.resistor_count += 1;
            }
            Some('C') => {
                if b != "vss" {
                    return Err(format!("shunt capacitor {id} not referenced to vss"));
                }
                self.caps.entry(a.to_string()).or_default().push(val);
                self.capacitor_count += 1;
            }
            _ => return Err(format!("unsupported SPICE primitive {id}")),
        }
        Ok(())
    }

    fn walk_ladder(
        &self,
        input: &str,
        output: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<(f64, f64, f64), String> {
        let mut node = input;
        let mut total_r = 0.0;
        let mut total_c = 0.0;
        let mut tau = 0.0;
        loop {
            if !seen.insert(node.to_string()) {
                return Err(format!("cycle or multiple drivers at node {node}"));
            }
            let local_c: f64 = self.caps.get(node).map_or(0.0, |v| v.iter().sum());
            total_c += local_c;
            tau += total_r * local_c;
            if node == output {
                if self.edges.contains_key(node) || local_c <= 0.0 || !tau.is_finite() {
                    return Err(format!("invalid terminal or delay at {output}"));
                }
                return Ok((total_r, total_c, tau));
            }
            let Some([(child, r)]) = self.edges.get(node).map(Vec::as_slice) else {
                return Err(format!("broken or branched ladder from {input} at {node}"));
            };
            total_r += r;
            node = child;
        }
    }

    fn finalize(self) -> Result<ParsedSubckt, String> {
        let mut seen = BTreeSet::new();
        let (r_ohm, c_f, tau_s) = if self.pins == ["in", "out"] {
            self.walk_ladder("in", "out", &mut seen)?
        } else if self.pins == ["in_p", "in_n", "out_p", "out_n"] {
            let p = self.walk_ladder("in_p", "out_p", &mut seen)?;
            let n = self.walk_ladder("in_n", "out_n", &mut seen)?;
            if p != n {
                return Err(format!("asymmetric differential ladders in {}", self.name));
            }
            p
        } else {
            return Err(format!("invalid signal pins in {}", self.name));
        };
        if seen != self.nodes {
            return Err(format!(
                "disconnected internal nodes in subcircuit {}",
                self.name
            ));
        }
        Ok(ParsedSubckt {
            name: self.name,
            pins: self.pins,
            resistor_count: self.resistor_count,
            capacitor_count: self.capacitor_count,
            channel_r_ohm: r_ohm,
            channel_c_ff: c_f * 1e15,
            channel_elmore_ps: tau_s * 1e12,
        })
    }
}

/// Independently parse a SPICE `.subckt` deck and verify structure, connectivity, and finite positive values.
pub fn validate_spice_deck(
    deck: &str,
    expected_subckts: usize,
) -> Result<Vec<ParsedSubckt>, String> {
    parse_deck(deck, expected_subckts, OpenCircuit::finalize)
}

pub(crate) fn parse_deck<T>(
    deck: &str,
    expected_subckts: usize,
    mut verify: impl FnMut(OpenCircuit) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    if !deck.starts_with(&format!("* {PROVENANCE}")) {
        return Err("SPICE deck missing [I] UNCALIBRATED provenance header".into());
    }
    let mut open: Option<OpenCircuit> = None;
    let mut subckt_names = BTreeSet::new();
    let mut parsed = Vec::new();
    for line in deck.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        match fields.as_slice() {
            [".subckt", name, pins @ .., "vss"] => {
                if open.is_some() {
                    return Err(format!("nested .subckt {name} before .ends"));
                }
                if !valid_identifier(name) {
                    return Err(format!("invalid .subckt identifier {name}"));
                }
                if !subckt_names.insert(name.to_ascii_lowercase()) {
                    return Err(format!("duplicate .subckt name {name}"));
                }
                let mut pin_set = BTreeSet::new();
                for &pin in pins {
                    if !valid_identifier(pin) || !pin_set.insert(pin.to_ascii_lowercase()) {
                        return Err(format!("invalid or duplicate pin {pin} in .subckt {name}"));
                    }
                }
                open = Some(OpenCircuit {
                    name: (*name).to_string(),
                    pins: pins.iter().map(|s| (*s).to_string()).collect(),
                    elements: BTreeSet::new(),
                    edges: BTreeMap::new(),
                    caps: BTreeMap::new(),
                    nodes: BTreeSet::new(),
                    resistor_count: 0,
                    capacitor_count: 0,
                });
            }
            [".ends", name] => {
                let circuit = open
                    .take()
                    .ok_or_else(|| format!("orphan .ends {name} without matching .subckt"))?;
                if circuit.name != *name {
                    return Err(format!(
                        "mismatched .ends {name} for open .subckt {}",
                        circuit.name
                    ));
                }
                parsed.push(verify(circuit)?);
            }
            _ => {
                let circuit = open
                    .as_mut()
                    .ok_or_else(|| format!("element outside .subckt: {trimmed}"))?;
                circuit.add_element(&fields)?;
            }
        }
    }
    if let Some(unclosed) = open {
        return Err(format!("unclosed .subckt {}", unclosed.name));
    }
    if parsed.len() != expected_subckts {
        return Err(format!(
            "expected {expected_subckts} subcircuits, found {}",
            parsed.len()
        ));
    }
    Ok(parsed)
}
