//! Emit the verified static comparison as JSON or Markdown.

#[path = "opt_bench/cases.rs"]
mod cases;

fn main() -> Result<(), String> {
    let report = recant_opt::opt_bench_report::run_opt_bench_suite(&cases::suite())?;
    match std::env::args().nth(1).as_deref() {
        None | Some("--json") => println!("{}", report.to_json()),
        Some("--markdown") => print!("{}", report.to_markdown()),
        Some(_) => return Err("expected --json or --markdown".into()),
    }
    Ok(())
}
