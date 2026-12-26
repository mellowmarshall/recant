use super::{MapError, Mapped, Unsupported, auto_sites, map_mem_on};
use crate::config::{Segment, Topology};
use crate::counters::{Crossing, crossing};
use crate::op::Op;
use recant_mir::wf::Checked;
use std::fmt::Write;

#[doc = "One rejected placement, including retries before a successful mapping."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFailure {
    #[doc = "Requested number of PEs per lane."]
    pub sites: usize,
    #[doc = "The exact refusal from the mapper."]
    pub cause: MapError,
}

#[doc = "Layout and mesh traffic for one static configuration segment across all lanes."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageTelemetry {
    #[doc = "Segment repeat times outer repeat. Traffic includes both factors."]
    pub executions: u64,
    #[doc = "Total routed length in word-hops. A link send counts once, port I/O never counts."]
    pub wire_length: u128,
    #[doc = "Word-hops on the busiest directed latch over all executions of this segment."]
    pub max_channel_congestion: u128,
    #[doc = "PEs using at least one temporary or clean, unsent home register."]
    pub ancilla_sites: usize,
    #[doc = "Largest distinct ancilla register footprint on any one PE of this segment."]
    pub max_ancillas_per_site: u32,
    #[doc = "Distance in rows between the outermost non-idle PEs, zero for an empty stage."]
    pub row_span: usize,
    #[doc = "Distance in columns between the outermost non-idle PEs."]
    pub col_span: usize,
}

#[doc = "Ordered diagnostics for one mapping request, including any rejected cluster sizes."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapTelemetry {
    #[doc = "Selected PEs per lane, or None when every attempt failed."]
    pub sites: Option<usize>,
    #[doc = "Segments in configuration order, without expanding loops or batches."]
    pub stages: Vec<StageTelemetry>,
    #[doc = "Refusals in attempt order. The original result retains the mapper's error policy."]
    pub failures: Vec<MapFailure>,
}

#[doc = "Map with promoted memory and optional fixed cluster size, recording all attempts."]
#[doc = "Use zero memory words for a register program and None for automatic placement."]
pub fn map_with_telemetry(
    c: &Checked,
    msize: usize,
    recv: &[usize],
    lanes: &[Vec<Vec<u32>>],
    sites: Option<usize>,
) -> (Result<Mapped, MapError>, MapTelemetry) {
    let mut failures = Vec::new();
    let mut attempt = |sites| {
        map_mem_on(c, msize, recv, lanes, sites).inspect_err(|cause| {
            failures.push(MapFailure {
                sites,
                cause: cause.clone(),
            });
        })
    };
    let result = match sites {
        Some(k) => attempt(k),
        None => auto_sites(lanes.len(), attempt),
    };
    let mut telemetry = result.as_ref().map(Mapped::telemetry).unwrap_or_default();
    telemetry.failures = failures;
    (result, telemetry)
}

impl Mapped {
    #[doc = "Measure the installed plan alone. Use [map_with_telemetry] for retry history."]
    pub fn telemetry(&self) -> MapTelemetry {
        let config = &self.plan.config;
        let mut masks = vec![0u32; self.regs.len()];
        for (cell, &(site, reg)) in self.home.iter().enumerate() {
            if self.sent.binary_search(&cell).is_err() {
                masks[site] |= 1 << reg.index();
            }
        }
        let mut ancillas = vec![0; config.topo.pes()];
        for lane in &self.lanes {
            for (i, site) in lane.sites.iter().enumerate() {
                let temps = self.regs[i].2;
                let stack = !(u32::MAX >> temps);
                ancillas[site.pe] = masks[i] | stack;
            }
        }
        let stages = config
            .segments
            .iter()
            .map(|segment| measure(config.topo, segment, config.repeat, &ancillas))
            .collect();
        MapTelemetry {
            sites: Some(self.regs.len()),
            stages,
            failures: Vec::new(),
        }
    }
}

fn measure(topo: Topology, seg: &Segment, outer: u32, ancillas: &[u32]) -> StageTelemetry {
    let mut stage = StageTelemetry {
        executions: u64::from(outer) * u64::from(seg.repeat),
        ..StageTelemetry::default()
    };
    let mut min = (topo.rows, topo.cols);
    let mut max = (0, 0);
    for (pe, &mask) in ancillas.iter().enumerate() {
        let mut channels = [0u128; 4];
        let mut used = 0u32;
        for slot in &seg.slots {
            let op = slot[pe];
            if op == Op::Nop {
                continue;
            }
            for reg in op.read_regs().into_iter().flatten() {
                used |= 1 << reg.index();
            }
            if crossing(&topo, pe, op) == Some(Crossing::Link) {
                let dir = op.dir().expect("a link has a direction");
                channels[dir.bits() as usize] += u128::from(stage.executions);
            }
        }
        if used == 0 {
            continue;
        }
        let (row, col) = topo.pos(pe);
        min = (min.0.min(row), min.1.min(col));
        max = (max.0.max(row), max.1.max(col));
        let pressure = (used & mask).count_ones();
        stage.ancilla_sites += usize::from(pressure > 0);
        stage.max_ancillas_per_site = stage.max_ancillas_per_site.max(pressure);
        for words in channels {
            stage.wire_length += words;
            stage.max_channel_congestion = stage.max_channel_congestion.max(words);
        }
    }
    stage.row_span = max.0.saturating_sub(min.0);
    stage.col_span = max.1.saturating_sub(min.1);
    stage
}

impl MapTelemetry {
    #[doc = "Stable JSON with integer counters, ordered segments and typed refusal details."]
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"sites":"#);
        match self.sites {
            Some(sites) => write!(out, "{sites}").unwrap(),
            None => out.push_str("null"),
        }
        out.push_str(r#","stages":["#);
        for (i, s) in self.stages.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            write!(
                out,
                concat!(
                    r#"{{"executions":{},"wire_length":{},"max_channel_congestion":{},"#,
                    r#""ancilla_sites":{},"max_ancillas_per_site":{},"row_span":{},"col_span":{}}}"#
                ),
                s.executions,
                s.wire_length,
                s.max_channel_congestion,
                s.ancilla_sites,
                s.max_ancillas_per_site,
                s.row_span,
                s.col_span
            )
            .unwrap();
        }
        out.push_str(r#"],"failures":["#);
        for (i, f) in self.failures.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            write!(out, r#"{{"sites":{},"#, f.sites).unwrap();
            match &f.cause {
                MapError::Registers {
                    vars,
                    consts,
                    temps,
                } => write!(
                    out,
                    r#""cause":"registers","vars":{vars},"consts":{consts},"temps":{temps}"#
                )
                .unwrap(),
                MapError::TooLong { ops } => {
                    write!(out, r#""cause":"too_long","ops":{ops}"#).unwrap()
                }
                MapError::Unsupported(form) => {
                    let form = match form {
                        Unsupported::Recursion => "recursion",
                        Unsupported::Memory => "memory",
                        Unsupported::Park => "park",
                        Unsupported::Arithmetic => "arithmetic",
                    };
                    write!(out, r#""cause":"unsupported","form":"{form}""#).unwrap();
                }
                MapError::Control { proc } => detail(&mut out, "control", "proc", proc),
                MapError::Assert { proc } => detail(&mut out, "assert", "proc", proc),
                MapError::Order { proc } => detail(&mut out, "order", "proc", proc),
                MapError::Shape(message) => detail(&mut out, "shape", "message", message),
            }
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

fn detail(out: &mut String, cause: &str, key: &str, value: &str) {
    write!(out, r#""cause":"{cause}","{key}":""#).unwrap();
    for ch in value.chars() {
        match ch {
            '"' | '\\' | '\0'..='\x1f' => write!(out, "\\u{:04x}", ch as u32).unwrap(),
            _ => out.push(ch),
        }
    }
    out.push('"');
}
