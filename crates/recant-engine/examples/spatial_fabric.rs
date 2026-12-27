//! Emit the verified 4-link spatial channel comparison and Kahn
//! stall-invariance torture report as strict RFC 8259 JSON or Markdown.

use recant_engine::spatial_fabric::build_spatial_fabric_report;

fn main() -> Result<(), String> {
    let report = build_spatial_fabric_report(500_000)?;
    match std::env::args().nth(1).as_deref() {
        Some("markdown") => print!("{}", report.to_markdown()),
        Some("json") | None => print!("{}", report.to_json()),
        _ => return Err("expected json or markdown".into()),
    }
    Ok(())
}
