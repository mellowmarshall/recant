//! Verify every legal rewind and write deterministic traces to the supplied directory.

#[path = "spatial_cluster/networks.rs"]
mod networks;
#[path = "spatial_time_travel/scenarios.rs"]
mod scenarios;

use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(std::env::args_os().nth(1).unwrap_or_else(|| ".".into()));
    let mut json = Vec::new();
    let mut markdown = String::from(
        "# Spatial PISA-T time travel\n\nEach run rewinds two ticks from a channel watchpoint and replays to the same checkpoint. Reversal from halt restores the initial state or stops at the last commit.\n\n",
    );
    let mut total = 0;
    for (report, pairs) in scenarios::run()? {
        total += pairs;
        json.push(format!(
            r#"{{"verified_pairs":{pairs},"session":{}}}"#,
            report.to_json()
        ));
        writeln!(
            markdown,
            "{}\nVerified {pairs} legal rewind pairs.\n",
            report.to_markdown()
        )?;
        println!("{} {:?} verified {pairs} pairs", report.name, report.policy);
    }
    let output = format!(
        r#"{{"verified_pairs":{total},"runs":[{}]}}"#,
        json.join(",")
    );
    fs::create_dir_all(&out)?;
    fs::write(out.join("spatial_debug.json"), output)?;
    fs::write(out.join("spatial_debug.md"), markdown)?;
    println!("Verified {total} legal rewind pairs");
    Ok(())
}
