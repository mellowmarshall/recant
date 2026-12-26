use std::fmt::Write;

use crate::gals_fft_demo::{FftMode, FftReport};
use crate::gals_wdm::{InterconnectSpec, PROVENANCE};
use crate::hybrid_report::push_json_str;

const CHECKS: &str = "Every row matches the lockstep engine and MIR interpreter on all 64 exported words per record and restores all island and FIFO state.";

pub(crate) fn number(x: f64) -> String {
    if x.is_finite() {
        format!("{x:?}")
    } else {
        "null".into()
    }
}

pub(crate) fn cell(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\\', "&#92;")
        .replace('|', "&#124;")
        .replace('`', "&#96;")
        .replace(['\u{2028}', '\u{2029}'], " ")
        .replace(char::is_control, " ")
}

fn physical(out: &mut String, mode: &FftMode) {
    let link = mode.link;
    let _ = write!(
        out,
        r#""fifo_depth_words":{},"flight_time_ps":{},"wavelength_lanes":{},"kind":"#,
        link.depth(),
        link.flight_ps(mode.clocks[0]),
        link.lanes()
    );
    match link {
        InterconnectSpec::SynchronousWire => push_json_str(out, "SynchronousWire"),
        InterconnectSpec::RtwoGalsSerDes {
            serdes_pj_per_bit, ..
        } => {
            let _ = write!(
                out,
                r#""RtwoGalsSerDes","serdes_pj_per_bit":{}"#,
                number(serdes_pj_per_bit)
            );
        }
        InterconnectSpec::WdmMicrocombLink {
            laser_comb_pj_per_bit,
            eoe_tx_rx_pj_per_bit,
            ..
        } => {
            let _ = write!(
                out,
                r#""WdmMicrocombLink","laser_comb_pj_per_bit":{},"eoe_tx_rx_pj_per_bit":{}"#,
                number(laser_comb_pj_per_bit),
                number(eoe_tx_rx_pj_per_bit)
            );
        }
    }
}

impl FftReport {
    /// Fixed key order, round-trip precision, null for non-finite values
    /// in edited reports. Links are ordered A to B, then B to A.
    pub fn to_json(&self) -> String {
        let mut out =
            String::from(r#"{"schema_version":"1.0.0","kernel":"fft8_q15","provenance":"#);
        push_json_str(&mut out, PROVENANCE);
        out.push_str(r#","checks":"#);
        push_json_str(&mut out, CHECKS);
        out.push_str(r#","outputs":["#);
        for (i, record) in self.outputs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('[');
            for (j, word) in record.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{word}");
            }
            out.push(']');
        }
        out.push_str(r#"],"rows":["#);
        for (i, row) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(r#"{"name":"#);
            push_json_str(&mut out, &row.mode.name);
            out.push(',');
            physical(&mut out, &row.mode);
            let _ = write!(
                out,
                r#","elapsed_ps":{},"islands":["#,
                row.forward.elapsed_ps
            );
            for (j, (clock, s)) in row.mode.clocks.iter().zip(&row.forward.islands).enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    concat!(
                        r#"{{"period_ps":{},"phase_ps":{},"active_ticks":{},"#,
                        r#""send_stalls":{},"recv_stalls":{}}}"#
                    ),
                    clock.period_ps, clock.phase_ps, s.active_ticks, s.send_stalls, s.recv_stalls
                );
            }
            out.push_str(r#"],"links":["#);
            for (j, l) in row.forward.links.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    concat!(
                        r#"{{"words":{},"max_occupancy":{},"peak_busy_lanes":{},"#,
                        r#""peak_lane_utilization":{},"flight_ps":{},"flight_cycles":{},"energy_pj":{}}}"#
                    ),
                    l.words,
                    l.max_occupancy,
                    l.peak_busy_lanes,
                    number(l.peak_lane_utilization),
                    l.flight_ps,
                    l.flight_cycles,
                    number(l.energy_pj)
                );
            }
            out.push_str("]}");
        }
        out.push_str("]}\n");
        out
    }

    /// Aggregate the two directions, showing peak occupancy and lane
    /// usage on either link. All costs are for forward execution only.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# fft8_q15 portability · {} records\n\n{PROVENANCE}\n\n{CHECKS}\n\n",
            self.outputs.len()
        );
        out.push_str("Forward runs. Periods and phases are in ps, in island order. Flight cycles sum across words.\n\n");
        out.push_str("| Mode | Periods | Phases | Depth | Peak FIFO | Peak lanes | Words | Send stalls | Recv stalls | Flight cycles | Elapsed ps | Link pJ |\n");
        out.push_str("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.rows {
            let run = &row.forward;
            let [a, b] = row.mode.clocks;
            let links = &run.links;
            let lanes = match row.mode.link.lanes() {
                0 => "—".to_owned(),
                n => {
                    let busy = links
                        .iter()
                        .map(|l| l.peak_busy_lanes)
                        .max()
                        .unwrap_or_default();
                    format!("{busy} / {n}")
                }
            };
            let _ = writeln!(
                out,
                "| {} | {} / {} | {} / {} | {} | {} | {lanes} | {} | {} | {} | {} | {} | {} |",
                cell(&row.mode.name),
                a.period_ps,
                b.period_ps,
                a.phase_ps,
                b.phase_ps,
                row.mode.link.depth(),
                links
                    .iter()
                    .map(|l| l.max_occupancy)
                    .max()
                    .unwrap_or_default(),
                links.iter().map(|l| l.words).sum::<u64>(),
                run.islands.iter().map(|s| s.send_stalls).sum::<u64>(),
                run.islands.iter().map(|s| s.recv_stalls).sum::<u64>(),
                links.iter().map(|l| l.flight_cycles).sum::<u128>(),
                run.elapsed_ps,
                number(links.iter().map(|l| l.energy_pj).sum())
            );
        }
        out
    }
}
