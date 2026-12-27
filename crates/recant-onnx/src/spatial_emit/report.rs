//! Deterministic execution evidence and separate link-only estimates.

use super::{Backward, Config, Model, Program, Verification};
use crate::tcn_report::{escape_md_cell, push_i32_array, push_json_str};
use std::fmt::Write;

const TAG: &str = "[I] UNCALIBRATED";
const ASSUMPTIONS: &str = "Link energy and flight plus serialization time use the R-MIR 32-bit link profiles for each observed word, including returns. The serial link rate excludes compute and overlap. FIFO SRAM covers only payload slots at four bytes each.";

/// Evidence for one source file, built only by successful live executions.
pub struct Case {
    model: String,
    file: String,
    config: Config,
    regions: usize,
    channels: usize,
    samples: Vec<(Vec<i32>, Verification)>,
    words: u64,
    energy_fj: u64,
    link_ps: u64,
}

impl Case {
    /// Check all inputs against the model that produced this program.
    pub fn run(program: &Program<'_>, file: &str, inputs: &[Vec<i32>]) -> Result<Self, String> {
        let mut samples = Vec::new();
        for input in inputs {
            samples.push((input.clone(), program.verify(input)?));
        }
        let (_, first) = samples.first().ok_or("no verification inputs")?;
        if samples.iter().any(|(_, v)| v.transfers != first.transfers) {
            return Err("data-dependent spatial transfer counts".into());
        }
        let mut energy_fj = 0;
        let mut link_ps = 0;
        for (link, &words) in program.profiles.iter().zip(&first.transfers) {
            energy_fj += words * (1000.0 * link.pj_per_word).round() as u64;
            link_ps += words * link.latency_ps;
        }
        let model = match program.model {
            Model::Tcn(spec) => spec.name.clone(),
            Model::Transformer(net) => {
                format!("Reversible Transformer ({} blocks)", net.blocks.len())
            }
        };
        Ok(Self {
            model,
            file: file.into(),
            config: program.config,
            regions: program.regions,
            channels: program.profiles.len(),
            words: first.transfers.iter().sum(),
            samples,
            energy_fj,
            link_ps,
        })
    }

    fn sram(&self) -> usize {
        self.channels * self.config.capacity * 4
    }

    fn rate(&self) -> u64 {
        1_000_000_000_000 / self.link_ps
    }

    fn restored(&self) -> usize {
        self.samples
            .iter()
            .filter(|(_, v)| v.backward == Backward::Restored)
            .count()
    }
}

/// RFC 8259 JSON including the observed output and both step counts per input.
pub fn json(cases: &[Case]) -> String {
    let mut out =
        String::from(r#"{"schema":"recant.onnx.spatial_emit.v1","edition":"2028","assumptions":"#);
    push_json_str(&mut out, &format!("{TAG} {ASSUMPTIONS}"));
    out.push_str(r#","cases":["#);
    for (i, c) in cases.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str(r#"{"model":"#);
        push_json_str(&mut out, &c.model);
        out.push_str(r#","source":"#);
        push_json_str(&mut out, &c.file);
        let cfg = c.config;
        let _ = write!(
            out,
            r#","fabric":"{}","capacity":{},"commit":{},"regions":{},"channels":{},"transfers":{},"forward_matches":{},"restored":{},"horizon_refusals":{}"#,
            cfg.mapping.link.name(),
            cfg.capacity,
            cfg.commit,
            c.regions,
            c.channels,
            c.words,
            c.samples.len(),
            c.restored(),
            c.samples.len() - c.restored()
        );
        let _ = write!(
            out,
            r#","projection":{{"provenance":"{TAG}","link_energy_fj":{},"fifo_sram_bytes":{},"serial_link_inferences_per_s":{}}},"runs":["#,
            c.energy_fj,
            c.sram(),
            c.rate()
        );
        for (j, (input, v)) in c.samples.iter().enumerate() {
            if j != 0 {
                out.push(',');
            }
            out.push_str(r#"{"input":"#);
            push_i32_array(&mut out, input);
            out.push_str(r#","output":"#);
            push_i32_array(&mut out, &v.output);
            let status = match v.backward {
                Backward::Restored => "restored",
                Backward::Horizon => "SHorizon",
            };
            let _ = write!(
                out,
                r#","forward_steps":{},"backward_steps":{},"backward":"{status}"}}"#,
                v.forward_steps, v.backward_steps
            );
        }
        out.push_str("]}");
    }
    out.push_str("]}\n");
    out
}

/// Markdown table of checked runs and separately tagged analytical estimates.
pub fn markdown(cases: &[Case]) -> String {
    let mut out = String::from("# Edition 2028 spatial inference\n\n");
    let n: usize = cases.iter().map(|c| c.samples.len()).sum();
    let restored: usize = cases.iter().map(Case::restored).sum();
    let _ = writeln!(
        out,
        "{} programs passed Law L13. R-MIR matched the quantized reference on {n} inputs, restored {restored} complete stores and refused {} reversals at SHorizon.\n",
        cases.len(),
        n - restored
    );
    out.push_str("| Model | Source | Fabric | Depth | Islands | Channels | Words moved | Matches | Restored | SHorizon |\n|---|---|---|---:|---:|---:|---:|---:|---:|---:|\n");
    for c in cases {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            escape_md_cell(&c.model),
            escape_md_cell(&c.file),
            c.config.mapping.link.name(),
            c.config.capacity,
            c.regions,
            c.channels,
            c.words,
            c.samples.len(),
            c.restored(),
            c.samples.len() - c.restored()
        );
    }
    let _ = writeln!(out, "\n## Link projections {TAG}\n\n{ASSUMPTIONS}\n");
    out.push_str("| Source | Link energy (fJ) | FIFO SRAM (bytes) | Serial link rate (inferences/s) | Provenance |\n|---|---:|---:|---:|---|\n");
    for c in cases {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {TAG} |",
            escape_md_cell(&c.file),
            c.energy_fj,
            c.sram(),
            c.rate()
        );
    }
    out
}
