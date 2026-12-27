use std::fmt::Write;

use recant_energy::system_envelope::{json_number, json_string, markdown_cell};

use super::{Alignment, Comparison, LegScore, Scorecard};
use crate::spatial_cluster::PROVENANCE;

const INPUTS: &str = "[S] CALIBRATED 10 MHz stage-2 inputs, median wire, first recovery point";

impl Alignment {
    fn json(&self) -> String {
        format!(
            r#"{{"offsets":{:?},"phase_aj":{:?},"papr":{},"cv":{}}}"#,
            self.offsets,
            self.phase_aj,
            json_number(self.papr),
            json_number(self.cv)
        )
    }
}

impl LegScore {
    fn json(&self) -> String {
        format!(
            concat!(
                r#"{{"leg":{},"cycles":{},"retired":{},"stages_aj":{:?},"floor_aj":{},"#,
                r#""bridge_aj":{},"total_aj":{},"synchronous":{},"optimized":{}}}"#
            ),
            json_string(self.leg),
            self.cycles,
            self.retired,
            self.stages_aj,
            self.floor_aj,
            self.bridge_aj,
            self.total_aj,
            self.synchronous.json(),
            self.optimized.json()
        )
    }
}

impl Comparison {
    fn family(&self) -> &'static str {
        if self.phases == 4 { "2LAL" } else { "S2LAL" }
    }

    fn json(&self) -> String {
        let legs = self
            .legs
            .iter()
            .map(LegScore::json)
            .collect::<Vec<_>>()
            .join(",");
        let horizon = self
            .horizon
            .map_or_else(|| "null".to_string(), |channel| channel.to_string());
        format!(
            concat!(
                r#"{{"name":{},"family":"{}","phase_count":{},"policy_pairs":{},"#,
                r#""outputs_equal":true,"restored":"{}","register_residue":0,"slot_residue":0,"#,
                r#""inverse_refused_channel":{},"legs":[{}]}}"#
            ),
            json_string(&self.name),
            self.family(),
            self.phases,
            self.pairs,
            if self.horizon.is_some() {
                "prefix"
            } else {
                "full"
            },
            horizon,
            legs
        )
    }
}

impl Scorecard {
    #[doc = "RFC 8259 scorecard with full precision and explicit calibration scope."]
    pub fn to_json(&self) -> String {
        let rows = self
            .0
            .iter()
            .map(Comparison::json)
            .collect::<Vec<_>>()
            .join(",");
        format!(
            concat!(
                r#"{{"schema":"recant.spatial_cluster_energy.v1","edition":"2028","#,
                r#""inputs":{},"provenance":{},"stage_order":["IF","ID","EX","MEM","WB"],"#,
                r#""clusters":[{}]}}"#,
                "\n"
            ),
            json_string(INPUTS),
            json_string(PROVENANCE),
            rows
        )
    }

    #[doc = "GFM tables with exact integer charges and round-trip PAPR and CV."]
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# Edition 2028 spatial cluster energy\n\n{INPUTS}.\n\n");
        writeln!(out, "The bridge, phase and cluster estimates are {PROVENANCE}. Each endpoint receives half the transfer cost. Two adjacent native ticks form one 2LAL phase. S2LAL uses one tick per phase.\n").unwrap();
        out.push_str("Each direction uses its own offsets. PAPR divides peak phase energy by mean phase energy. CV divides population standard deviation by the same mean. Both include clocked waits and data hold.\n\n");
        out.push_str("| Cluster | Clock | Leg | PAPR zero | PAPR optimized | CV zero | CV optimized | Offsets | Total (aJ) |\n|---|---|---|---:|---:|---:|---:|---|---:|\n");
        for row in &self.0 {
            for leg in &row.legs {
                let (a, b) = (&leg.synchronous, &leg.optimized);
                writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} | {} | {:?} | {} |",
                    markdown_cell(&row.name),
                    row.family(),
                    leg.leg,
                    a.papr,
                    b.papr,
                    a.cv,
                    b.cv,
                    b.offsets,
                    leg.total_aj
                )
                .unwrap();
            }
        }
        out.push_str("\n## Energy by stage (aJ)\n\n| Cluster | Clock | Leg | IF | ID | EX | MEM | WB | Floor | Bridges |\n|---|---|---|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.0 {
            for leg in &row.legs {
                let [fetch, id, ex, mem, wb] = leg.stages_aj;
                writeln!(
                    out,
                    "| {} | {} | {} | {fetch} | {id} | {ex} | {mem} | {wb} | {} | {} |",
                    markdown_cell(&row.name),
                    row.family(),
                    leg.leg,
                    leg.floor_aj,
                    leg.bridge_aj
                )
                .unwrap();
            }
        }
        out.push_str("\n## Lockstep\n\nAll checked Kahn outputs match. Both phase sums equal the ledger total. Register and slot residue is zero over the reversible interval.\n\n");
        out.push_str("| Cluster | Clock | Policy pairs | Restored | Inverse refused on channel |\n|---|---|---:|---|---:|\n");
        for row in &self.0 {
            let (scope, channel) = match row.horizon {
                Some(c) => ("prefix", c.to_string()),
                None => ("full", "—".to_owned()),
            };
            writeln!(
                out,
                "| {} | {} | {} | {scope} | {channel} |",
                markdown_cell(&row.name),
                row.family(),
                row.pairs
            )
            .unwrap();
        }
        out
    }
}
