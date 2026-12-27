#![doc = "Run the PISA-T spatial suite and write JSON and Markdown to the given directory."]

#[path = "spatial_pisa/networks.rs"]
mod networks;
#[path = "spatial_pisa/report.rs"]
mod report;

use recant_backend::spatial::{
    SpatialBackendError, lower_spatial_to_pisa, run_lowered_forward, run_lowered_roundtrip,
};
use recant_mir::spatial::{SchedulePolicy, cost::PROVENANCE, exec_forward};
use report::{checked_energy, json_string, markdown_cell};
use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut rows = Vec::new();
    let mut markdown = format!("# Spatial PISA-T v0.1\n\n{PROVENANCE}\n\n");
    markdown.push_str("The pipeline runs 2lal → s2lal → rtwo → optical. Counts include HALT in the image and exclude its stopping attempt from successful steps. Each row checks MIR state, transfers, receipts and issue order. Reverse runs compare the complete machine.\n\n");
    markdown.push_str("| Network | Policy | MIR ops | RAM words | Instructions | fstep | bstep | MIR parity | Link pJ | Link ps |\n|---|---|---:|---:|---:|---:|---:|---|---:|---:|\n");
    for case in networks::suite() {
        for policy in SchedulePolicy::ALL {
            let base = lower_spatial_to_pisa(&case.program, policy)?;
            let image = base.for_input(&case.initial)?;
            let expected = exec_forward(&case.program, &case.initial, policy)?;
            let run = if expected.committed.is_empty() {
                run_lowered_roundtrip(&image, &case.initial)?
            } else {
                assert!(matches!(
                    run_lowered_roundtrip(&image, &case.initial),
                    Err(SpatialBackendError::IrreversibleCommit(_))
                ));
                run_lowered_forward(&image, &case.initial)?
            };
            assert_eq!(run.execution, expected);
            let name = &case.name;
            let policy = format!("{policy:?}");
            let ops = image.schedule_len();
            let ram = image.memory().words;
            let instructions = image.instruction_count();
            let forward = run.forward_steps;
            let backward = run.backward_steps;
            let reverse = if run.restored.is_some() {
                "restored"
            } else {
                "refused"
            };
            let cost = &image.cost;
            let energy = checked_energy(cost)?;
            rows.push(format!(
                concat!(
                    r#"{{"network":{},"policy":{},"mir_ops":{},"ram_words":{},"instructions":{},"#,
                    r#""fstep":{},"bstep":{},"reverse":{},"mir_parity":true,"cost":{}}}"#
                ),
                json_string(name),
                json_string(&policy),
                ops,
                ram,
                instructions,
                forward,
                backward,
                json_string(reverse),
                cost.to_json()
            ));
            let back = if run.restored.is_some() {
                backward.to_string()
            } else {
                reverse.into()
            };
            writeln!(
                markdown,
                "| {} | {} | {ops} | {ram} | {instructions} | {forward} | {} | pass | {energy} | {} |",
                markdown_cell(name),
                markdown_cell(&policy),
                markdown_cell(&back),
                cost.total_latency_ps
            )?;
        }
    }
    let json = format!(
        r#"{{"schema":"recant.backend.spatial_pisa.v1","provenance":{},"runs":[{}]}}"#,
        json_string(PROVENANCE),
        rows.join(",\n")
    );
    fs::create_dir_all(&directory)?;
    fs::write(directory.join("spatial_backend.json"), format!("{json}\n"))?;
    fs::write(directory.join("spatial_backend.md"), markdown)?;
    Ok(())
}
