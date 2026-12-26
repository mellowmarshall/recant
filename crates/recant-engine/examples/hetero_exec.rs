//! Emit a verified heterogeneous comparison as JSON or Markdown.

use recant_engine::hetero_report::{Conditions, compare_workloads};

fn main() -> Result<(), String> {
    let report = compare_workloads(Conditions::default())?;
    match std::env::args().nth(1).as_deref() {
        Some("markdown") => print!("{}", report.to_markdown()),
        Some("json") | None => print!("{}", report.to_json()),
        _ => return Err("expected json or markdown".into()),
    }
    Ok(())
}
