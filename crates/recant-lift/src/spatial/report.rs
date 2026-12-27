use super::{LiftError, LiftedPipeline, Witness};
use recant_mir::spatial::Execution;
use std::fmt::Write;

/// Counts for one differential execution, with the original result words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiftReport {
    name: String,
    stages: usize,
    firings: usize,
    channels: usize,
    transfers: usize,
    rmir: usize,
    steps: usize,
    pisa: usize,
    outputs: Vec<u32>,
}

impl LiftReport {
    /// Attach the backend round-trip witness after its machine restoration
    /// check. PISA-T steps exclude the terminal HALT.
    pub fn checked(
        name: &str,
        lift: &LiftedPipeline,
        witness: &Witness,
        emulated: &Execution,
        forward: usize,
        backward: usize,
    ) -> Result<Self, LiftError> {
        if emulated != &witness.forward
            || witness.backward.state != witness.initial
            || forward == 0
            || forward != backward
            || lift.schedule() != witness.forward.schedule
        {
            return Err(LiftError::Mismatch);
        }
        Ok(Self {
            name: name.into(),
            stages: lift.islands.len(),
            firings: lift.islands.iter().map(|s| s.firings).sum(),
            channels: lift.program.topology.channels.len(),
            transfers: emulated.transfers.values().map(Vec::len).sum(),
            rmir: lift
                .islands
                .iter()
                .map(|s| s.lifted.stats.rmir_instructions * s.firings)
                .sum(),
            steps: lift.schedule.len(),
            pisa: forward,
            outputs: witness.outputs.clone(),
        })
    }

    /// Deterministic RFC 8259 document, in caller order.
    pub fn json(rows: &[Self]) -> String {
        let mut out =
            String::from(r#"{"schema":"recant.lift.spatial.v1","edition":"2028","pipelines":["#);
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(r#"{"name":""#);
            for c in row.name.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\0'..='\x1f' | '<' | '>' | '&' => {
                        let _ = write!(out, "\\u{:04x}", c as u32);
                    }
                    _ => out.push(c),
                }
            }
            let _ = write!(
                out,
                concat!(
                    r#"","stages":{},"firings":{},"channels":{},"transfers":{},"rmir_instructions":{},"#,
                    r#""spatial_steps":{},"pisa_forward":{},"pisa_backward":{},"outputs":{:?}}}"#
                ),
                row.stages,
                row.firings,
                row.channels,
                row.transfers,
                row.rmir,
                row.steps,
                row.pisa,
                row.pisa,
                row.outputs
            );
        }
        out.push_str("]}\n");
        out
    }

    /// A GFM table. Escape punctuation in labels and keep each row on one line.
    pub fn markdown(rows: &[Self]) -> String {
        let mut out = String::from(concat!(
            "# Edition 2028 streaming lifts\n\n",
            "Each row compares native functions, scalar R-MIR, spatial MIR and PISA-T. ",
            "Step counts exclude HALT. Both reverse runs restored the entry state.\n\n",
            "| Pipeline | Stages | Firings | Channels | Transfers | R-MIR instructions | Spatial steps | PISA-T forward | PISA-T backward | Outputs |\n",
            "|:---|---:|---:|---:|---:|---:|---:|---:|---:|:---|\n"
        ));
        for row in rows {
            out.push_str("| ");
            for c in row.name.chars() {
                match c {
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '&' => out.push_str("&amp;"),
                    c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => out.push(' '),
                    c if c.is_ascii_punctuation() => {
                        out.push('\\');
                        out.push(c);
                    }
                    _ => out.push(c),
                }
            }
            let _ = writeln!(
                out,
                " | {} | {} | {} | {} | {} | {} | {} | {} | {:?} |",
                row.stages,
                row.firings,
                row.channels,
                row.transfers,
                row.rmir,
                row.steps,
                row.pisa,
                row.pisa,
                row.outputs
            );
        }
        out
    }
}
