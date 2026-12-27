use super::{Comparison, Fault, FaultReport, Locations, Metrics, Outcome, SchedulePolicy};
use crate::profile_flame::markdown_text;
use crate::profile_format::{escape_json_str, push_finite_f64};
use crate::spatial_cluster::{ChannelId, ClusterLinkKind};
use std::collections::BTreeMap;
use std::fmt::{Display, Write};

#[doc = "Schema identifier for the suite report."]
pub const SCHEMA: &str = "recant.emu.spatial_verify.v1";

#[doc = "One named topology per entry in lexical order."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuiteReport {
    #[doc = "Cases by caller-supplied name."]
    pub cases: BTreeMap<String, CaseReport>,
}

#[doc = "Physical links and verification runs for a topology."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseReport {
    #[doc = "Link technology by channel ID."]
    pub links: BTreeMap<ChannelId, ClusterLinkKind>,
    #[doc = "Runs in canonical issue policy order."]
    pub policies: BTreeMap<SchedulePolicy, PolicyReport>,
}

#[doc = "Clean comparison and a fresh replay per fault."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyReport {
    #[doc = "Relative to the clock-driven traversal."]
    pub comparison: Comparison,
    #[doc = "Individual injection results in execution order."]
    pub faults: Vec<FaultReport>,
}

fn quote(text: &str) -> String {
    let mut out = String::new();
    escape_json_str(text, &mut out);
    out
}

fn array(items: impl IntoIterator<Item = impl Display>) -> String {
    let values = items.into_iter().map(|v| v.to_string()).collect::<Vec<_>>();
    format!("[{}]", values.join(","))
}

fn locations(changes: &Locations) -> String {
    format!(
        r#"{{"islands":{},"registers":{},"memory":{},"channels":{}}}"#,
        array(changes.islands.iter().map(|i| i.0)),
        array(
            changes
                .registers
                .iter()
                .map(|(i, r)| format!("[{},{}]", i.0, r))
        ),
        array(
            changes
                .memory
                .iter()
                .map(|(i, r)| format!("[{},{}]", i.0, r))
        ),
        array(changes.channels.iter().map(|c| c.0)),
    )
}

fn fault_json(result: &FaultReport) -> String {
    use Fault::*;
    let fault = match result.fault {
        RegisterBitFlip {
            island,
            reg,
            bit_mask,
            ..
        } => format!(
            r#""kind":"RegisterBitFlip","island":{},"reg":{reg},"bit_mask":{bit_mask}"#,
            island.0
        ),
        PostHorizonReverse {
            island,
            commit_channel,
        } => format!(
            r#""kind":"PostHorizonReverse","island":{},"channel":{}"#,
            island.0, commit_channel.0
        ),
        ChannelWordFlip {
            channel,
            transfer_index,
            bit_mask,
        } => format!(
            r#""kind":"ChannelWordFlip","channel":{},"transfer_index":{transfer_index},"bit_mask":{bit_mask}"#,
            channel.0
        ),
        ChannelDrop {
            channel,
            transfer_index,
        } => format!(
            r#""kind":"ChannelDrop","channel":{},"transfer_index":{transfer_index}"#,
            channel.0
        ),
        ChannelDuplicate {
            channel,
            transfer_index,
        } => format!(
            r#""kind":"ChannelDuplicate","channel":{},"transfer_index":{transfer_index}"#,
            channel.0
        ),
    };
    let optional =
        |value: &Option<Locations>| value.as_ref().map_or_else(|| "null".into(), locations);
    let error = result
        .error
        .as_ref()
        .map_or_else(|| "null".into(), |e| quote(&format!("{e:?}")));
    format!(
        r#"{{{fault},"cycle":{},"outcome":"{:?}","error":{error},"affected":{},"terminal":{},"residual":{}}}"#,
        result.cycle,
        result.outcome,
        locations(&result.affected),
        optional(&result.terminal),
        optional(&result.residual)
    )
}

fn metrics_json(metrics: &Metrics) -> String {
    let horizon = metrics
        .horizon
        .map_or_else(|| "null".into(), |(i, c)| format!("[{},{}]", i.0, c.0));
    let channels = array(metrics.channels.iter().map(|(id, row)| {
        let receipts = metrics.receipts.get(id).map_or(&[][..], Vec::as_slice);
        format!(
            r#"{{"channel":{},"occupancy":{},"peak":{},"stalls":{},"receipts":{receipts:?}}}"#,
            id.0, row.occupancy, row.peak, row.stalls
        )
    }));
    format!(
        r#"{{"forward":{},"backward":{},"makespan_ps":{},"stalls":{},"horizon":{horizon},"channels":{channels}}}"#,
        metrics.forward,
        metrics.backward,
        metrics.makespan_ps,
        metrics.stalls()
    )
}

fn row_json(row: &PolicyReport) -> String {
    let c = &row.comparison;
    let first = c.first.as_ref().map_or_else(
        || "null".into(),
        |d| {
            format!(
                r#"{{"cycle":{},"locations":{}}}"#,
                d.cycle,
                locations(&d.locations)
            )
        },
    );
    let peaks = array(
        c.peak_delta
            .iter()
            .map(|(id, delta)| format!("[{},{}]", id.0, delta)),
    );
    let mut ratio = String::new();
    push_finite_f64(
        c.baseline.makespan_ps as f64 / c.candidate.makespan_ps as f64,
        &mut ratio,
    );
    format!(
        concat!(
            r#"{{"left":"{:?}","right":"{:?}","baseline":{},"candidate":{},"first":{},"peak_delta":{},"#,
            r#""stall_delta":{},"makespan_delta_ps":{},"speedup":{},"terminal":{},"backward_equivalent":{},"equivalent":{},"faults":{}}}"#
        ),
        c.left,
        c.right,
        metrics_json(&c.baseline),
        metrics_json(&c.candidate),
        first,
        peaks,
        c.stall_delta,
        c.makespan_delta_ps,
        ratio,
        locations(&c.terminal),
        c.backward_equivalent,
        c.equivalent(),
        array(row.faults.iter().map(fault_json))
    )
}

impl SuiteReport {
    #[doc = "True when all endpoints agree and every injected fault was detected."]
    pub fn passed(&self) -> bool {
        self.cases
            .values()
            .flat_map(|case| case.policies.values())
            .all(|row| {
                row.comparison.equivalent()
                    && row.faults.iter().all(|f| f.outcome != Outcome::Masked)
            })
    }

    #[doc = "Stable RFC 8259 JSON with ordered coordinates and no wall-clock fields."]
    pub fn to_json(&self) -> String {
        let cases = array(self.cases.iter().map(|(name, case)| {
            let links =
                array(case.links.iter().map(|(id, kind)| {
                    format!(r#"{{"channel":{},"link":"{}"}}"#, id.0, kind.name())
                }));
            let policies = array(case.policies.values().map(row_json));
            format!(
                r#"{{"name":{},"links":{links},"policies":{policies}}}"#,
                quote(name)
            )
        }));
        format!(
            "{{\"schema\":\"{SCHEMA}\",\"passed\":{},\"cases\":{cases}}}\n",
            self.passed()
        )
    }

    #[doc = "Markdown timing and injection tables with escaped user text."]
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# Spatial verification\n\n`{SCHEMA}`\n\n");
        out.push_str("Deltas use ClockDriven as the reference. Times are logical picoseconds. Cycles start at one. Send indices start at zero.\n\n");
        out.push_str("| Case | Policy | Forward | Backward | First difference | Stalls | Δ stalls | Time | Δ time | Peak Δ by channel | Horizon | Equivalent |\n");
        out.push_str("|---|---|---:|---:|---:|---:|---:|---:|---:|---|---|---|\n");
        let mut faults = String::from(
            "\n## Faults\n\n| Case | Policy | Cycle | Injection | Outcome | Error | Affected locations |\n|---|---|---:|---|---|---|---|\n",
        );
        for (name, case) in &self.cases {
            let name = markdown_text(name);
            for (policy, row) in &case.policies {
                let c = &row.comparison;
                let m = &c.candidate;
                let first = c
                    .first
                    .as_ref()
                    .map_or_else(|| "—".into(), |d| d.cycle.to_string());
                let peaks = c
                    .peak_delta
                    .iter()
                    .map(|(k, v)| format!("{}={v:+}", k.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let horizon = m
                    .horizon
                    .map_or_else(|| "—".into(), |(i, k)| format!("{} / {}", i.0, k.0));
                let _ = writeln!(
                    out,
                    "| {name} | {policy:?} | {} | {} | {first} | {} | {} | {} | {} | {peaks} | {horizon} | {} |",
                    m.forward,
                    m.backward,
                    m.stalls(),
                    c.stall_delta,
                    m.makespan_ps,
                    c.makespan_delta_ps,
                    c.equivalent()
                );
                for f in &row.faults {
                    let error = f
                        .error
                        .as_ref()
                        .map_or_else(|| "—".into(), |e| markdown_text(&format!("{e:?}")));
                    let _ = writeln!(
                        faults,
                        "| {name} | {policy:?} | {} | {:?} | {:?} | {error} | {} |",
                        f.cycle,
                        f.fault,
                        f.outcome,
                        locations(&f.affected)
                    );
                }
            }
        }
        out.push_str(&faults);
        out
    }
}
