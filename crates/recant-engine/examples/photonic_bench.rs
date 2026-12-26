//! Print the default [I] UNCALIBRATED suite as JSON or Markdown.

use recant_engine::photonic_bench::{BenchConfig, run_benchmarks};

fn main() -> Result<(), String> {
    let markdown = match std::env::args().nth(1).as_deref() {
        Some("markdown") => true,
        Some("json") | None => false,
        _ => return Err("expected json or markdown".into()),
    };
    let report = run_benchmarks(BenchConfig::default())?;
    print!(
        "{}",
        if markdown {
            report.to_markdown()
        } else {
            report.to_json()
        }
    );
    Ok(())
}
